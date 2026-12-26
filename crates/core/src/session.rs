//! Phase 111 : enregistrer une partie et la rejouer à l'identique pour retrouver un bug.
//!
//! Une [`Session`] (fichier `.sesession`) contient l'état du monde au départ, puis, pour chaque
//! tick, **ce qui est venu de l'extérieur** de la logique et l'**empreinte** de l'état obtenu :
//!
//! - les entrées (touches, actions, joueurs), par canaux ([`SessionHooks::channel`]) ;
//! - les modifications faites entre deux ticks (éditeur, outils MCP, réseau), relevées en
//!   comparant le monde à la fin d'un tick et au début du suivant : rien à déclarer.
//!
//! Rejouer la session repose l'état de départ, remet les mêmes entrées et compare l'empreinte à
//! chaque tick. Le premier écart donne le tick et les composants qui diffèrent.
//!
//! L'état des jeux vit dans l'ECS (règle d'architecture n° 1) : les composants enregistrés
//! suffisent. Une brique qui garde un cache à elle (monde physique, tirages au sort des
//! scripts) déclare une remise à zéro avec [`SessionHooks::reset`].
//!
//! Outil de mise au point : relever tout le monde deux fois par tick coûte de l'ordre de
//! quelques millisecondes pour mille entités. Sans enregistrement, le coût est nul.

use std::collections::BTreeMap;
use std::io::Write;

use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{
    AttachedTo, ComponentRegistry, EntityId, IdAllocator, PARENT, SerializedComponents, ensure_id,
    find_entity, parent_id, parents_first, propagate_attachments, refresh_attachments,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{CoreError, Engine, MousePoint, PressedKeys, SceneOrder, Tick, scene_entities};

/// Version du format `.sesession`.
pub const SESSION_VERSION: u32 = 1;
/// Extension des parties enregistrées.
pub const SESSION_EXTENSION: &str = "sesession";
/// Durée maximale par défaut : 10 minutes à 20 Hz.
pub const DEFAULT_SESSION_TICKS: usize = 12_000;

/// Canal interne : prochain identifiant d'entité.
const NEXT_ID: &str = "next_id";

/// Une entité de l'état de départ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionEntity {
    /// Identifiant stable.
    pub id: u64,
    /// Rang dans la scène chargée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u64>,
    /// Composants enregistrés.
    pub components: SerializedComponents,
}

/// Modification d'une entité venue de l'extérieur de la logique.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionChange {
    /// Entité créée.
    Create(SessionEntity),
    /// Entité supprimée.
    Delete {
        /// Identifiant stable.
        id: u64,
    },
    /// Composants ajoutés, modifiés ou retirés.
    Edit {
        /// Identifiant stable.
        id: u64,
        /// Nouvelles valeurs.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        set: SerializedComponents,
        /// Composants retirés.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
    },
}

/// Empreinte de l'état : une par type de composant, et une pour l'ensemble.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    /// Empreinte de tout l'état.
    pub total: u64,
    /// Empreinte de chaque type de composant.
    pub parts: BTreeMap<String, u64>,
}

/// Un tick enregistré.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionTick {
    /// Canaux d'entrée dont la valeur a changé.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, Value>,
    /// Modifications faites avant ce tick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<SessionChange>,
    /// Empreinte de l'état après le tick (hexadécimal).
    pub hash: String,
    /// Empreintes par composant qui ont changé depuis le tick précédent (`None` : ce
    /// composant n'existe plus).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, Option<String>>,
}

/// Une partie enregistrée (fichier `.sesession`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    /// Version du format ([`SESSION_VERSION`]).
    pub version: u32,
    /// Version du moteur qui a enregistré : une autre version peut donner un autre résultat.
    pub engine: String,
    /// Fréquence logique (Hz).
    pub tick_rate: f64,
    /// Numéro du premier tick.
    pub start_tick: u64,
    /// Graine donnée aux tirages au sort au départ.
    pub seed: u64,
    /// Systèmes désactivés au départ (noms courts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled: Vec<String>,
    /// État de départ.
    pub entities: Vec<SessionEntity>,
    /// Ticks enregistrés.
    pub ticks: Vec<SessionTick>,
}

impl Session {
    /// Lit une session. `origin` sert dans les messages d'erreur.
    ///
    /// # Errors
    /// JSON invalide ou version inconnue.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CoreError> {
        let session: Self = serde_json::from_str(text)
            .map_err(|e| CoreError::Session(format!("{origin} illisible : {e}")))?;
        if session.version != SESSION_VERSION {
            return Err(CoreError::Session(format!(
                "{origin} en version {}, ce moteur lit la version {SESSION_VERSION}",
                session.version
            )));
        }
        // Laisse de la marge au compteur de ticks pendant la relecture.
        if session.start_tick > u64::MAX / 2 {
            return Err(CoreError::Session(format!(
                "{origin} : start_tick {} démesuré",
                session.start_tick
            )));
        }
        Ok(session)
    }

    /// Texte JSON, un tick par ligne.
    ///
    /// # Errors
    /// Valeur non sérialisable.
    pub fn to_json(&self) -> Result<String, CoreError> {
        let error = |e: serde_json::Error| CoreError::Session(e.to_string());
        let mut head = serde_json::to_value(self).map_err(error)?;
        let mut out = String::from("{\n");
        if let Some(map) = head.as_object_mut() {
            map.remove("entities");
            map.remove("ticks");
            for (key, value) in map {
                out.push_str(&format!("  \"{key}\": {value},\n"));
            }
        }
        let mut list = |name: &str, lines: Vec<String>, end: &str| {
            out.push_str(&format!("  \"{name}\": [\n    "));
            out.push_str(&lines.join(",\n    "));
            out.push_str(&format!("\n  ]{end}\n"));
        };
        let entities = self.entities.iter().map(serde_json::to_string);
        list(
            "entities",
            entities.collect::<Result<_, _>>().map_err(error)?,
            ",",
        );
        let ticks = self.ticks.iter().map(serde_json::to_string);
        list("ticks", ticks.collect::<Result<_, _>>().map_err(error)?, "");
        out.push_str("}\n");
        Ok(out)
    }
}

type ReadChannel = fn(&mut World) -> Option<Value>;
type WriteChannel = fn(&mut World, &Value) -> Result<(), String>;
type Reset = fn(&mut World, u64);
type Busy = fn(&mut World) -> Option<String>;

/// Ce que chaque brique du moteur branche sur l'enregistrement (ressource ECS).
#[derive(Resource, Clone, Default)]
pub struct SessionHooks {
    channels: Vec<(&'static str, ReadChannel, WriteChannel)>,
    resets: Vec<(&'static str, Reset)>,
    busy: Vec<(&'static str, Busy)>,
}

impl std::fmt::Debug for SessionHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionHooks")
            .field(
                "channels",
                &self.channels.iter().map(|c| c.0).collect::<Vec<_>>(),
            )
            .field(
                "resets",
                &self.resets.iter().map(|c| c.0).collect::<Vec<_>>(),
            )
            .field("busy", &self.busy.iter().map(|c| c.0).collect::<Vec<_>>())
            .finish()
    }
}

impl SessionHooks {
    /// Canaux de base : touches enfoncées, point visé à la souris, pause.
    #[must_use]
    pub(crate) fn base() -> Self {
        let mut hooks = Self::default();
        hooks.channel(
            "keys",
            |world| {
                let keys = &world.get_resource::<PressedKeys>()?.0;
                (!keys.is_empty()).then(|| Value::from_iter(keys.iter().cloned()))
            },
            |world, value| {
                let keys = Option::<std::collections::BTreeSet<String>>::deserialize(value)
                    .map_err(|e| e.to_string())?;
                world.insert_resource(PressedKeys(keys.unwrap_or_default()));
                Ok(())
            },
        );
        hooks.channel(
            "mouse",
            |world| {
                let point = world.get_resource::<MousePoint>()?.0?;
                Some(Value::from(point.to_vec()))
            },
            |world, value| {
                let point = Option::<[f32; 2]>::deserialize(value).map_err(|e| e.to_string())?;
                world.insert_resource(MousePoint(point));
                Ok(())
            },
        );
        hooks.channel("paused", crate::GamePaused::read, crate::GamePaused::write);
        hooks
    }

    /// Ajoute une entrée : `read` donne sa valeur au début du tick, `write` la remet pendant la
    /// relecture (`null` si `read` avait donné `None`). Un nom déjà pris est remplacé.
    pub fn channel(&mut self, name: &'static str, read: ReadChannel, write: WriteChannel) {
        self.channels.retain(|c| c.0 != name);
        self.channels.push((name, read, write));
    }

    /// Ajoute une remise à zéro, appelée au départ de l'enregistrement et de la relecture avec
    /// la même graine. À utiliser pour un cache qui se reconstruit depuis l'ECS.
    pub fn reset(&mut self, name: &'static str, reset: Reset) {
        self.resets.retain(|c| c.0 != name);
        self.resets.push((name, reset));
    }

    /// Ajoute une raison de ne pas toucher au monde (joueurs connectés) : la relecture est alors
    /// refusée, et l'enregistrement ne reconstruit pas le monde au départ.
    pub fn busy(&mut self, name: &'static str, busy: Busy) {
        self.busy.retain(|c| c.0 != name);
        self.busy.push((name, busy));
    }
}

/// Une entité relevée.
struct Captured {
    entity: Entity,
    order: Option<u64>,
    components: SerializedComponents,
}

/// État relevé : entités dans l'ordre de la scène, et index par identifiant.
#[derive(Default)]
struct State {
    order: Vec<u64>,
    entities: BTreeMap<u64, Captured>,
}

impl State {
    fn capture(world: &mut World, registry: &ComponentRegistry) -> Result<Self, CoreError> {
        let mut state = Self::default();
        for entity in scene_entities(world, registry) {
            let Some(id) = ensure_id(world, entity) else {
                continue;
            };
            let captured = Captured {
                entity,
                order: world.get::<SceneOrder>(entity).map(|o| o.0),
                components: registry.serialize_entity(world, entity)?,
            };
            state.order.push(id.0);
            state.entities.insert(id.0, captured);
        }
        Ok(state)
    }

    fn into_entities(mut self) -> Vec<SessionEntity> {
        self.order
            .iter()
            .filter_map(|id| {
                let e = self.entities.remove(id)?;
                Some(SessionEntity {
                    id: *id,
                    order: e.order,
                    components: e.components,
                })
            })
            .collect()
    }

    fn fingerprint(&self) -> Fingerprint {
        let mut parts: BTreeMap<&str, Fnv> = BTreeMap::new();
        for (id, entity) in &self.entities {
            for (name, value) in &entity.components {
                let hash = parts.entry(name).or_default();
                let _ = hash.write_all(&id.to_le_bytes());
                // Écrire dans une empreinte n'échoue pas.
                let _ = serde_json::to_writer(&mut *hash, value);
            }
        }
        let mut total = Fnv::default();
        for id in self.entities.keys() {
            let _ = total.write_all(&id.to_le_bytes());
        }
        let parts: BTreeMap<String, u64> = parts
            .into_iter()
            .map(|(name, hash)| (name.to_owned(), hash.0))
            .collect();
        for (name, hash) in &parts {
            let _ = total.write_all(name.as_bytes());
            let _ = total.write_all(&hash.to_le_bytes());
        }
        Fingerprint {
            total: total.0,
            parts,
        }
    }

    /// Ce qui a changé entre `self` (fin du tick précédent) et `now` (début du suivant).
    fn changes(&self, now: &Self) -> Vec<SessionChange> {
        let mut out: Vec<SessionChange> = Vec::new();
        for (id, old) in &self.entities {
            // Même identifiant sur une autre entité (scène rechargée) : recréée.
            if now.entities.get(id).is_none_or(|e| e.entity != old.entity) {
                out.push(SessionChange::Delete { id: *id });
            }
        }
        for id in &now.order {
            let Some(new) = now.entities.get(id) else {
                continue;
            };
            let Some(old) = self.entities.get(id).filter(|o| o.entity == new.entity) else {
                out.push(SessionChange::Create(SessionEntity {
                    id: *id,
                    order: new.order,
                    components: new.components.clone(),
                }));
                continue;
            };
            let set: SerializedComponents = new
                .components
                .iter()
                .filter(|(name, value)| old.components.get(*name) != Some(value))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let remove: Vec<String> = old
                .components
                .keys()
                .filter(|name| !new.components.contains_key(*name))
                .cloned()
                .collect();
            if !set.is_empty() || !remove.is_empty() {
                out.push(SessionChange::Edit {
                    id: *id,
                    set,
                    remove,
                });
            }
        }
        out
    }
}

/// Empreinte FNV-1a 64 bits : simple, stable d'une machine et d'une version à l'autre.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Write for Fnv {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Empreinte de l'état du monde : la même valeur veut dire le même état, au bit près.
///
/// # Errors
/// Composant non sérialisable.
pub fn world_fingerprint(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<Fingerprint, CoreError> {
    Ok(State::capture(world, registry)?.fingerprint())
}

fn hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// Crée des entités dans l'ordre donné, parents d'abord.
fn spawn_all(
    world: &mut World,
    registry: &ComponentRegistry,
    entities: Vec<SessionEntity>,
) -> Result<(), CoreError> {
    let entities = parents_first(entities, |e| (Some(e.id), parent_id(&e.components)));
    for e in entities {
        world
            .get_resource_or_insert_with(IdAllocator::default)
            .reserve(EntityId(e.id));
        let mut entity = world.spawn(EntityId(e.id));
        if let Some(order) = e.order {
            entity.insert(SceneOrder(order));
        }
        for (name, value) in e.components {
            registry.insert(&mut entity, &name, value)?;
        }
        let entity = entity.id();
        refresh_attachments(world, entity);
    }
    Ok(())
}

fn despawn_scene(world: &mut World, registry: &ComponentRegistry) {
    for entity in scene_entities(world, registry) {
        // Un enfant a pu partir avec son parent.
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
}

fn apply_changes(
    world: &mut World,
    registry: &ComponentRegistry,
    changes: &[SessionChange],
) -> Result<(), CoreError> {
    let mut created = Vec::new();
    for change in changes {
        match change {
            SessionChange::Delete { id } => {
                if let Some(entity) = find_entity(world, EntityId(*id)) {
                    world.despawn(entity);
                }
            }
            SessionChange::Create(e) => created.push(e.clone()),
            SessionChange::Edit { .. } => {}
        }
    }
    spawn_all(world, registry, created)?;
    for change in changes {
        let SessionChange::Edit { id, set, remove } = change else {
            continue;
        };
        let entity = find_entity(world, EntityId(*id)).ok_or_else(|| {
            CoreError::Session(format!(
                "entité {id} introuvable pendant la relecture : l'état a déjà divergé"
            ))
        })?;
        for name in remove {
            registry.remove(&mut world.entity_mut(entity), name)?;
        }
        for (name, value) in set {
            // La position d'un objet attaché découle de sa place locale et de son parent.
            let derived = (name == "Transform" || name == "Transform3d")
                && world.get::<AttachedTo>(entity).is_some();
            if !derived {
                registry.insert(&mut world.entity_mut(entity), name, value.clone())?;
            }
        }
        if set.contains_key(PARENT) {
            refresh_attachments(world, entity);
        }
    }
    propagate_attachments(world);
    Ok(())
}

/// Lit tous les canaux.
fn read_channels(world: &mut World) -> BTreeMap<String, Value> {
    let hooks = world
        .get_resource_or_insert_with(SessionHooks::base)
        .clone();
    let mut out = BTreeMap::new();
    let next = world.get_resource::<IdAllocator>().map(IdAllocator::peek);
    out.insert(NEXT_ID.to_owned(), next.map_or(Value::Null, Value::from));
    for (name, read, _) in &hooks.channels {
        out.insert((*name).to_owned(), read(world).unwrap_or(Value::Null));
    }
    out
}

fn write_channels(world: &mut World, values: &BTreeMap<String, Value>) -> Result<(), CoreError> {
    let hooks = world
        .get_resource_or_insert_with(SessionHooks::base)
        .clone();
    for (name, value) in values {
        if name == NEXT_ID {
            if let Some(next) = value.as_u64() {
                world.insert_resource(IdAllocator::starting_at(next));
            }
            continue;
        }
        let Some((_, _, write)) = hooks.channels.iter().find(|c| c.0 == name.as_str()) else {
            let known: Vec<&str> = hooks.channels.iter().map(|c| c.0).collect();
            return Err(CoreError::Session(format!(
                "entrée « {name} » inconnue ici ; entrées connues : {} (rejouer avec le même programme : client, serveur ou éditeur)",
                known.join(", ")
            )));
        };
        write(world, value).map_err(|e| CoreError::Session(format!("entrée « {name} » : {e}")))?;
    }
    Ok(())
}

/// Première raison de ne pas remplacer le monde (joueurs connectés…).
fn busy_reason(world: &mut World) -> Option<String> {
    let hooks = world
        .get_resource_or_insert_with(SessionHooks::base)
        .clone();
    hooks.busy.iter().find_map(|(_, busy)| busy(world))
}

/// Enregistrement en cours.
pub(crate) struct Recorder {
    session: Session,
    inputs: BTreeMap<String, Value>,
    last: State,
    parts: BTreeMap<String, u64>,
    pending: SessionTick,
    max_ticks: usize,
    /// Pourquoi l'enregistrement s'est arrêté seul.
    stopped: Option<String>,
}

/// État d'un enregistrement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordingStatus {
    /// Ticks enregistrés.
    pub ticks: usize,
    /// Limite de ticks.
    pub max_ticks: usize,
    /// Raison de l'arrêt automatique, s'il a eu lieu.
    pub stopped: Option<String>,
}

impl Recorder {
    fn before(&mut self, world: &mut World, registry: &ComponentRegistry) -> Result<(), CoreError> {
        // Range les déplacements d'objets attachés faits hors tick avant de comparer.
        propagate_attachments(world);
        let now = State::capture(world, registry)?;
        self.pending = SessionTick {
            changes: self.last.changes(&now),
            ..SessionTick::default()
        };
        for (name, value) in read_channels(world) {
            if self.inputs.get(&name) != Some(&value) {
                self.pending.inputs.insert(name.clone(), value.clone());
                self.inputs.insert(name, value);
            }
        }
        Ok(())
    }

    fn after(&mut self, world: &mut World, registry: &ComponentRegistry) -> Result<(), CoreError> {
        // L'identifiant suivant a pu avancer pendant le tick : il est rejoué, pas une entrée.
        self.last = State::capture(world, registry)?;
        self.inputs = read_channels(world);
        let print = self.last.fingerprint();
        let mut tick = std::mem::take(&mut self.pending);
        tick.hash = hex(print.total);
        for (name, hash) in &print.parts {
            if self.parts.get(name) != Some(hash) {
                tick.parts.insert(name.clone(), Some(hex(*hash)));
            }
        }
        for name in self.parts.keys() {
            if !print.parts.contains_key(name) {
                tick.parts.insert(name.clone(), None);
            }
        }
        self.parts = print.parts;
        self.session.ticks.push(tick);
        if self.session.ticks.len() >= self.max_ticks {
            self.stopped = Some(format!("limite de {} ticks atteinte", self.max_ticks));
        }
        Ok(())
    }
}

/// Premier tick où la relecture ne donne pas le même état.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Divergence {
    /// Rang dans la session (0 = premier tick enregistré).
    pub index: usize,
    /// Numéro du tick.
    pub tick: u64,
    /// Composants dont l'empreinte diffère.
    pub components: Vec<String>,
    /// Empreinte enregistrée.
    pub expected: String,
    /// Empreinte obtenue.
    pub found: String,
}

/// Résultat d'une relecture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionReport {
    /// Ticks rejoués.
    pub ticks: usize,
    /// `true` si chaque empreinte est identique.
    pub identical: bool,
    /// Premier écart.
    pub divergence: Option<Divergence>,
    /// Paniques attrapées pendant la relecture : `(tick, système, message)`.
    pub faults: Vec<(u64, String, String)>,
    /// Remarque (autre version du moteur…).
    pub note: Option<String>,
}

/// Départ d'une partie : entités, entrées, heure et numéros. Y revenir autant de fois que voulu
/// donne à chaque fois la même partie pour les mêmes entrées (phase 217).
#[derive(Debug, Clone)]
pub struct StartPoint {
    entities: Vec<SessionEntity>,
    channels: BTreeMap<String, Value>,
    tick: u64,
    disabled: Vec<String>,
}

impl StartPoint {
    /// Entités au départ, dans l'ordre de la scène.
    #[must_use]
    pub fn entities(&self) -> &[SessionEntity] {
        &self.entities
    }
}

/// Options d'une relecture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayOptions {
    /// Nombre de ticks à rejouer (tous par défaut).
    pub ticks: Option<usize>,
    /// Garde le monde tel qu'il est au dernier tick rejoué, pour l'examiner. Sinon le monde
    /// d'avant la relecture est remis.
    pub keep: bool,
    /// Continue après un écart (sinon la relecture s'y arrête).
    pub past_divergence: bool,
}

impl Engine {
    /// Commence à enregistrer la partie. Le monde est d'abord reposé à neuf (mêmes entités,
    /// mêmes valeurs), sauf si des joueurs sont connectés : l'enregistrement et la relecture
    /// partent ainsi exactement du même point.
    ///
    /// # Errors
    /// Enregistrement déjà en cours, ou composant non sérialisable.
    pub fn start_recording(&mut self, max_ticks: usize, seed: u64) -> Result<(), CoreError> {
        if let Some(r) = &self.recorder {
            return Err(CoreError::Session(format!(
                "un enregistrement est déjà en cours ({} ticks)",
                r.session.ticks.len()
            )));
        }
        propagate_attachments(&mut self.world);
        let entities = State::capture(&mut self.world, &self.registry)?.into_entities();
        if busy_reason(&mut self.world).is_none() {
            let next = self.world.get_resource::<IdAllocator>().copied();
            despawn_scene(&mut self.world, &self.registry);
            spawn_all(&mut self.world, &self.registry, entities.clone())?;
            if let Some(next) = next {
                self.world.insert_resource(next);
            }
        }
        self.reset_caches(seed);
        let session = Session {
            version: SESSION_VERSION,
            engine: crate::ENGINE_VERSION.to_owned(),
            tick_rate: 1.0 / self.step().as_secs_f64(),
            start_tick: self.tick_count(),
            seed,
            disabled: self.disabled_systems(),
            entities,
            ticks: Vec::new(),
        };
        self.recorder = Some(Box::new(Recorder {
            session,
            inputs: BTreeMap::new(),
            last: State::capture(&mut self.world, &self.registry)?,
            parts: BTreeMap::new(),
            pending: SessionTick::default(),
            max_ticks: max_ticks.max(1),
            stopped: None,
        }));
        Ok(())
    }

    /// Arrête l'enregistrement et rend la partie.
    ///
    /// # Errors
    /// Aucun enregistrement en cours.
    pub fn stop_recording(&mut self) -> Result<Session, CoreError> {
        self.recorder.take().map(|r| r.session).ok_or_else(|| {
            CoreError::Session("aucun enregistrement en cours (start_recording)".to_owned())
        })
    }

    /// Enregistrement en cours.
    #[must_use]
    pub fn recording(&self) -> Option<RecordingStatus> {
        self.recorder.as_ref().map(|r| RecordingStatus {
            ticks: r.session.ticks.len(),
            max_ticks: r.max_ticks,
            stopped: r.stopped.clone(),
        })
    }

    pub(crate) fn record_before(&mut self) {
        let Some(mut r) = self.recorder.take() else {
            return;
        };
        if r.stopped.is_none()
            && let Err(e) = r.before(&mut self.world, &self.registry)
        {
            r.stopped = Some(e.to_string());
        }
        self.recorder = Some(r);
    }

    pub(crate) fn record_after(&mut self) {
        let Some(mut r) = self.recorder.take() else {
            return;
        };
        if r.stopped.is_none()
            && let Err(e) = r.after(&mut self.world, &self.registry)
        {
            r.stopped = Some(e.to_string());
        }
        self.recorder = Some(r);
    }

    /// Remet à zéro les caches des briques, avec la même graine à chaque fois.
    fn reset_caches(&mut self, seed: u64) {
        self.reset_internal_caches();
        let hooks = self
            .world
            .get_resource_or_insert_with(SessionHooks::base)
            .clone();
        for (_, reset) in &hooks.resets {
            reset(&mut self.world, seed);
        }
    }

    /// Ramène l'horloge du jeu à `tick` et oublie ce que les briques gardent hors de l'ECS
    /// (contacts, vent, minuteries…) : la partie suivante repart comme la première. `seed` :
    /// graine des tirages au hasard. Les entités ne changent pas.
    pub fn rewind(&mut self, tick: u64, seed: u64) {
        self.world.insert_resource(Tick(tick));
        self.reset_caches(seed);
    }

    /// Relève l'état du monde pour y revenir ensuite ([`Self::return_to`]).
    ///
    /// # Errors
    /// Composant non sérialisable.
    pub fn start_point(&mut self) -> Result<StartPoint, CoreError> {
        propagate_attachments(&mut self.world);
        Ok(StartPoint {
            entities: State::capture(&mut self.world, &self.registry)?.into_entities(),
            channels: read_channels(&mut self.world),
            tick: self.tick_count(),
            disabled: self.disabled_systems(),
        })
    }

    /// Revient à `start` : mêmes entités, mêmes entrées, même heure, caches oubliés. `seed` :
    /// graine des tirages au hasard. Un système arrêté par une panique repart.
    ///
    /// # Errors
    /// Enregistrement en cours, joueurs connectés, ou composant refusé.
    pub fn return_to(&mut self, start: &StartPoint, seed: u64) -> Result<(), CoreError> {
        if self.recorder.is_some() {
            return Err(CoreError::Session(
                "arrêter l'enregistrement en cours avant de revenir au départ".to_owned(),
            ));
        }
        if let Some(reason) = busy_reason(&mut self.world) {
            return Err(CoreError::Session(format!(
                "retour au départ refusé ici : {reason}"
            )));
        }
        despawn_scene(&mut self.world, &self.registry);
        spawn_all(&mut self.world, &self.registry, start.entities.clone())?;
        self.world.insert_resource(Tick(start.tick));
        self.reset_caches(seed);
        write_channels(&mut self.world, &start.channels)?;
        self.set_disabled_systems(&start.disabled);
        Ok(())
    }

    /// Rejoue une partie et compare l'empreinte de l'état à chaque tick.
    ///
    /// # Errors
    /// Enregistrement en cours, joueurs connectés, autre fréquence logique, entrée ou
    /// composant inconnu de ce programme. Le monde d'avant est alors remis.
    pub fn replay_session(
        &mut self,
        session: &Session,
        options: ReplayOptions,
    ) -> Result<SessionReport, CoreError> {
        if self.recorder.is_some() {
            return Err(CoreError::Session(
                "arrêter l'enregistrement en cours avant de rejouer une partie".to_owned(),
            ));
        }
        if let Some(reason) = busy_reason(&mut self.world) {
            return Err(CoreError::Session(format!(
                "relecture refusée ici : {reason} ; rejouer dans l'éditeur ou sur un serveur vide"
            )));
        }
        let rate = 1.0 / self.step().as_secs_f64();
        if (rate - session.tick_rate).abs() > 1e-6 {
            return Err(CoreError::Session(format!(
                "partie enregistrée à {} Hz, ce moteur tourne à {rate} Hz",
                session.tick_rate
            )));
        }
        // Ce qu'il faut remettre après.
        propagate_attachments(&mut self.world);
        let entities = State::capture(&mut self.world, &self.registry)?.into_entities();
        let channels = read_channels(&mut self.world);
        let tick = self.tick_count();
        let disabled = self.disabled_systems();

        self.replaying = true;
        let result = self.run_session(session, options);
        self.replaying = false;
        if options.keep && result.is_ok() {
            return result;
        }
        despawn_scene(&mut self.world, &self.registry);
        spawn_all(&mut self.world, &self.registry, entities)?;
        self.reset_caches(session.seed);
        write_channels(&mut self.world, &channels)?;
        self.world.insert_resource(Tick(tick));
        self.set_disabled_systems(&disabled);
        result
    }

    fn run_session(
        &mut self,
        session: &Session,
        options: ReplayOptions,
    ) -> Result<SessionReport, CoreError> {
        despawn_scene(&mut self.world, &self.registry);
        spawn_all(&mut self.world, &self.registry, session.entities.clone())?;
        self.world.insert_resource(Tick(session.start_tick));
        self.reset_caches(session.seed);
        self.set_disabled_systems(&session.disabled);
        let first_fault = self.faults().total();
        let mut report = SessionReport {
            ticks: 0,
            identical: true,
            divergence: None,
            faults: Vec::new(),
            note: (session.engine != crate::ENGINE_VERSION).then(|| {
                format!(
                    "partie enregistrée avec la version {} du moteur, rejouée avec la {}",
                    session.engine,
                    crate::ENGINE_VERSION
                )
            }),
        };
        let mut expected: BTreeMap<&str, &str> = BTreeMap::new();
        let count = options.ticks.unwrap_or(usize::MAX).min(session.ticks.len());
        for (index, recorded) in session.ticks[..count].iter().enumerate() {
            let tick = self.tick_count();
            // Après un écart, une entité peut manquer : ce n'est plus une erreur.
            if let Err(e) = apply_changes(&mut self.world, &self.registry, &recorded.changes)
                && report.identical
            {
                return Err(e);
            }
            write_channels(&mut self.world, &recorded.inputs)?;
            self.tick();
            report.ticks += 1;
            for (name, hash) in &recorded.parts {
                match hash {
                    Some(hash) => expected.insert(name, hash),
                    None => expected.remove(name.as_str()),
                };
            }
            let print = world_fingerprint(&mut self.world, &self.registry)?;
            let found = hex(print.total);
            if found == recorded.hash || !report.identical {
                continue;
            }
            let mut components: Vec<String> = print
                .parts
                .iter()
                .filter(|(name, hash)| expected.get(name.as_str()) != Some(&hex(**hash).as_str()))
                .map(|(name, _)| name.clone())
                .collect();
            components.extend(
                expected
                    .keys()
                    .filter(|name| !print.parts.contains_key(**name))
                    .map(|name| (*name).to_owned()),
            );
            report.identical = false;
            report.divergence = Some(Divergence {
                index,
                tick,
                components,
                expected: recorded.hash.clone(),
                found,
            });
            if !options.past_divergence {
                break;
            }
        }
        report.faults = self
            .faults()
            .since(first_fault)
            .map(|f| (f.tick, f.system.clone(), f.message.clone()))
            .collect();
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use se_ecs::system::{Query, Res};
    use se_ecs::{Name, Parent, Transform, Transform3d};

    use super::*;
    use crate::FixedStep;

    /// Avance avec la touche « d », et rebondit sur les autres : l'ordre compte.
    fn walk(keys: Res<PressedKeys>, step: Res<FixedStep>, mut q: Query<&mut Transform>) {
        for (i, mut t) in q.iter_mut().enumerate() {
            let push = if keys.0.contains("d") { 3.0 } else { -0.7 };
            t.translation.x += push * step.0 * (i as f32 + 1.0);
            t.translation.y = (t.translation.x * 12.9).sin() * t.translation.y.cos();
        }
    }

    fn engine() -> Engine {
        let mut engine = Engine::new(20.0).unwrap();
        engine.add_fixed_systems(walk);
        for i in 0..5 {
            engine.world.spawn(Transform::from_xy(i as f32, 1.0));
        }
        engine
    }

    fn record(engine: &mut Engine) -> Session {
        engine.run_ticks(7);
        engine.start_recording(1000, 42).unwrap();
        for tick in 0..60_u64 {
            let mut keys = PressedKeys::default();
            if tick % 10 < 4 {
                keys.0.insert("d".to_owned());
            }
            engine.world.insert_resource(keys);
            // Modifications venues de l'extérieur : création, changement, suppression.
            if tick == 12 {
                let parent = engine
                    .world
                    .spawn((Name::new("bateau"), Transform3d::from_xyz(1.0, 0.0, 0.0)))
                    .id();
                let child = engine
                    .world
                    .spawn((Name::new("marin"), Transform3d::from_xyz(1.0, 2.0, 0.3)))
                    .id();
                se_ecs::attach(&mut engine.world, child, parent, None).unwrap();
            }
            if tick == 20 {
                let mut q = engine.world.query::<(&Name, &mut Transform3d)>();
                for (name, mut t) in q.iter_mut(&mut engine.world) {
                    t.translation.x += if name.0 == "marin" { 0.1 } else { 5.3 };
                }
            }
            if tick == 30 {
                let mut q = engine.world.query::<(Entity, &Name)>();
                let boat = q.iter(&engine.world).find(|(_, n)| n.0 == "bateau");
                let boat = boat.unwrap().0;
                engine.world.despawn(boat);
            }
            engine.tick();
        }
        engine.stop_recording().unwrap()
    }

    #[test]
    fn returning_to_the_start_gives_the_same_game_again() {
        let mut engine = engine();
        engine.run_ticks(3);
        let start = engine.start_point().unwrap();
        assert_eq!(start.entities().len(), 5);
        let mut play = |engine: &mut Engine| {
            engine.return_to(&start, 7).unwrap();
            for tick in 0..40 {
                let mut keys = PressedKeys::default();
                if tick > 20 {
                    keys.0.insert("d".to_owned());
                }
                engine.world.insert_resource(keys);
                engine.tick();
            }
            engine.world.spawn(Transform::from_xy(9.0, 9.0));
            (
                engine.tick_count(),
                world_fingerprint(&mut engine.world, &engine.registry).unwrap(),
            )
        };
        let first = play(&mut engine);
        assert_eq!(first, play(&mut engine));
        assert_eq!(first.0, 43);
    }

    #[test]
    fn a_replayed_session_gives_the_same_fingerprint_at_every_tick() {
        let mut live = engine();
        let session = record(&mut live);
        assert_eq!(session.ticks.len(), 60);
        assert_eq!(session.start_tick, 7);
        let text = session.to_json().unwrap();
        let session = Session::from_json(&text, "« s »").unwrap();

        // Dans un moteur neuf, comme après avoir reçu le fichier d'un joueur.
        let mut other = engine();
        let report = other
            .replay_session(&session, ReplayOptions::default())
            .unwrap();
        assert!(report.identical, "{report:?}");
        assert_eq!(report.ticks, 60);

        // Dans le moteur d'origine : le monde d'avant est remis.
        let before = world_fingerprint(&mut live.world, &live.registry).unwrap();
        let report = live
            .replay_session(&session, ReplayOptions::default())
            .unwrap();
        assert!(report.identical, "{report:?}");
        let after = world_fingerprint(&mut live.world, &live.registry).unwrap();
        assert_eq!(before, after);
        assert_eq!(live.tick_count(), 67);

        // Arrêt au tick 15 pour regarder : le marin est sur son bateau.
        let options = ReplayOptions {
            ticks: Some(15),
            keep: true,
            ..ReplayOptions::default()
        };
        live.replay_session(&session, options).unwrap();
        assert_eq!(live.tick_count(), 22);
        assert_eq!(live.world.query::<&Parent>().iter(&live.world).count(), 1);
    }

    #[test]
    fn a_difference_is_located() {
        let mut session = record(&mut engine());
        // Une touche a été perdue au tick 40.
        session.ticks[40].inputs.clear();
        session.ticks[44].inputs.clear();
        let report = engine()
            .replay_session(&session, ReplayOptions::default())
            .unwrap();
        let divergence = report.divergence.unwrap();
        assert_eq!((divergence.index, divergence.tick), (40, 47));
        assert_eq!(divergence.components, ["Transform"]);
    }

    #[test]
    fn recording_stops_at_its_limit_and_errors_are_clear() {
        let mut engine = engine();
        assert!(engine.stop_recording().is_err());
        engine.start_recording(3, 1).unwrap();
        assert!(engine.start_recording(3, 1).is_err());
        engine.run_ticks(10);
        let status = engine.recording().unwrap();
        assert_eq!(status.ticks, 3);
        assert!(status.stopped.unwrap().contains("limite de 3 ticks"));
        let mut session = engine.stop_recording().unwrap();
        session.tick_rate = 60.0;
        let error = engine
            .replay_session(&session, ReplayOptions::default())
            .unwrap_err();
        assert!(error.to_string().contains("60 Hz"), "{error}");
    }
}

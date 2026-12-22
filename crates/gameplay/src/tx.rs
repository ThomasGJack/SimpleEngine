//! Transactions de gameplay : lire l'état, préparer des écritures, tout appliquer d'un coup.
//!
//! Une action (donner un objet, échanger, fabriquer…) s'exécute dans une [`Tx`] : elle lit les
//! composants (en voyant ses propres écritures en attente) et prépare ses modifications.
//! Rien ne touche le monde tant que l'action n'a pas réussi : une erreur au milieu d'un échange
//! n'enlève donc jamais un objet d'un côté sans le donner de l'autre (pas de duplication, pas
//! de perte). Le résultat est ensuite :
//!
//! - appliqué directement ([`Pending::apply`]) pour les scripts et les systèmes à pas fixe
//!   (composants typés, sans passer par JSON) ;
//! - ou converti en une [`Command::Batch`] ([`Pending::into_command`]) pour le MCP et
//!   l'éditeur : annulable, et notée dans le journal IA.

use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;

use bevy_ecs::component::{Component, Mutable};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{EntityWorldMut, World};
use se_command::{Command, EntityId, IdAllocator};
use se_core::Tick;
use se_ecs::{ComponentRegistry, Name, SerializedComponents};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::events::{GameEvent, GameEvents};
use crate::{GameResult, GameplayError};

/// Composant de gameplay : sérialisable, enregistré sous [`GameComponent::NAME`].
pub trait GameComponent:
    Component<Mutability = Mutable> + Clone + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// Nom dans le registre des composants (scènes, MCP, Luau).
    const NAME: &'static str;
}

impl GameComponent for Name {
    const NAME: &'static str = "Name";
}

impl GameComponent for se_ecs::Transform3d {
    const NAME: &'static str = "Transform3d";
}

impl GameComponent for se_senses::Perception {
    const NAME: &'static str = "Perception";
}

impl GameComponent for se_ecs::Model3d {
    const NAME: &'static str = "Model3d";
}

impl GameComponent for se_physics::Collider3d {
    const NAME: &'static str = "Collider3d";
}

impl GameComponent for se_ecs::Transform {
    const NAME: &'static str = "Transform";
}

/// Valeur de composant en attente d'écriture.
pub trait Staged: Send + Sync {
    /// Nom du composant.
    fn name(&self) -> &'static str;
    /// Insère la valeur typée dans l'entité.
    fn insert_into(self: Box<Self>, entity: &mut EntityWorldMut<'_>);
    /// Valeur JSON (commandes annulables).
    fn to_json(&self) -> Value;
    /// Pour relire la valeur typée.
    fn as_any(&self) -> &dyn Any;
}

impl<T: GameComponent> Staged for T {
    fn name(&self) -> &'static str {
        T::NAME
    }
    fn insert_into(self: Box<Self>, entity: &mut EntityWorldMut<'_>) {
        entity.insert(*self);
    }
    fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Emballe un composant pour [`Tx::create`].
pub fn staged<T: GameComponent>(value: T) -> Box<dyn Staged> {
    Box::new(value)
}

enum Write {
    Set {
        id: EntityId,
        value: Box<dyn Staged>,
    },
    Remove {
        id: EntityId,
        name: &'static str,
    },
    Create {
        id: EntityId,
        components: Vec<Box<dyn Staged>>,
    },
    Delete {
        id: EntityId,
    },
    File {
        path: PathBuf,
        contents: Option<Vec<u8>>,
    },
}

/// Index ID stable → entité, revalidé à chaque lecture et reconstruit si besoin.
#[derive(Resource, Debug, Default)]
pub struct EntityIndex {
    map: HashMap<EntityId, Entity>,
}

/// Entité portant l'ID stable `id` (index amorti en O(1)).
pub fn find_entity(world: &mut World, id: EntityId) -> Option<Entity> {
    if let Some(index) = world.get_resource::<EntityIndex>()
        && let Some(&e) = index.map.get(&id)
        && world.get::<EntityId>(e) == Some(&id)
    {
        return Some(e);
    }
    let mut query = world.query::<(Entity, &EntityId)>();
    let map: HashMap<EntityId, Entity> = query.iter(world).map(|(e, i)| (*i, e)).collect();
    let found = map.get(&id).copied();
    world.insert_resource(EntityIndex { map });
    found
}

/// Transaction : lectures cohérentes, écritures en attente.
pub struct Tx<'w> {
    world: &'w mut World,
    writes: Vec<Write>,
    events: Vec<GameEvent>,
    label: String,
}

impl<'w> Tx<'w> {
    /// Nouvelle transaction sur `world`, décrite par `label` (historique des commandes).
    pub fn new(world: &'w mut World, label: impl Into<String>) -> Self {
        Self {
            world,
            writes: Vec::new(),
            events: Vec::new(),
            label: label.into(),
        }
    }

    /// Lecture seule du monde (ressources, données).
    #[must_use]
    pub fn world(&self) -> &World {
        self.world
    }

    /// Accès direct au monde : réservé aux données hors état de jeu (définitions, caches).
    pub fn world_mut(&mut self) -> &mut World {
        self.world
    }

    /// Tick logique courant.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.world.get_resource::<Tick>().map_or(0, |t| t.0)
    }

    /// Ressource du monde.
    #[must_use]
    pub fn resource<R: Resource>(&self) -> Option<&R> {
        self.world.get_resource::<R>()
    }

    fn pending_state(&self, id: EntityId) -> Option<bool> {
        for w in self.writes.iter().rev() {
            match w {
                Write::Create { id: i, .. } if *i == id => return Some(true),
                Write::Delete { id: i } if *i == id => return Some(false),
                _ => {}
            }
        }
        None
    }

    /// Vrai si l'entité existe (en tenant compte des créations / suppressions en attente).
    pub fn exists(&mut self, id: EntityId) -> bool {
        match self.pending_state(id) {
            Some(state) => state,
            None => find_entity(self.world, id).is_some(),
        }
    }

    /// Erreur lisible si l'entité n'existe pas.
    ///
    /// # Errors
    /// [`GameplayError::NoEntity`].
    pub fn check(&mut self, id: EntityId) -> GameResult<()> {
        if self.exists(id) {
            Ok(())
        } else {
            Err(GameplayError::NoEntity { id: id.0 })
        }
    }

    /// Composant `T` de l'entité, en voyant les écritures en attente.
    ///
    /// # Errors
    /// [`GameplayError::NoEntity`] si l'entité n'existe pas.
    pub fn get<T: GameComponent>(&mut self, id: EntityId) -> GameResult<Option<T>> {
        for w in self.writes.iter().rev() {
            match w {
                Write::Set { id: i, value } if *i == id && value.name() == T::NAME => {
                    return Ok(value.as_any().downcast_ref::<T>().cloned());
                }
                Write::Remove { id: i, name } if *i == id && *name == T::NAME => return Ok(None),
                Write::Create { id: i, components } if *i == id => {
                    return Ok(components
                        .iter()
                        .find(|c| c.name() == T::NAME)
                        .and_then(|c| c.as_any().downcast_ref::<T>().cloned()));
                }
                Write::Delete { id: i } if *i == id => {
                    return Err(GameplayError::NoEntity { id: id.0 });
                }
                _ => {}
            }
        }
        let entity = find_entity(self.world, id).ok_or(GameplayError::NoEntity { id: id.0 })?;
        Ok(self.world.get::<T>(entity).cloned())
    }

    /// Composant `T` obligatoire ; `hint` dit comment l'ajouter.
    ///
    /// # Errors
    /// Entité absente ou composant manquant.
    pub fn require<T: GameComponent>(&mut self, id: EntityId, hint: &str) -> GameResult<T> {
        self.get::<T>(id)?
            .ok_or_else(|| GameplayError::MissingComponent {
                id: id.0,
                component: T::NAME.to_owned(),
                hint: hint.to_owned(),
            })
    }

    /// Prépare l'écriture du composant `T`.
    ///
    /// # Errors
    /// [`GameplayError::NoEntity`] si l'entité n'existe pas.
    pub fn set<T: GameComponent>(&mut self, id: EntityId, value: T) -> GameResult<()> {
        self.check(id)?;
        self.writes.push(Write::Set {
            id,
            value: Box::new(value),
        });
        Ok(())
    }

    /// Prépare le retrait du composant `T`.
    ///
    /// # Errors
    /// [`GameplayError::NoEntity`] si l'entité n'existe pas.
    pub fn remove<T: GameComponent>(&mut self, id: EntityId) -> GameResult<()> {
        self.check(id)?;
        self.writes.push(Write::Remove { id, name: T::NAME });
        Ok(())
    }

    /// Prépare la création d'une entité ; renvoie son futur ID.
    pub fn create(&mut self, components: Vec<Box<dyn Staged>>) -> EntityId {
        let id = self.reserve();
        self.create_as(id, components);
        id
    }

    /// Réserve un ID, pour des entités qui se citent entre elles ; à créer ensuite avec
    /// [`Tx::create_as`].
    pub fn reserve(&mut self) -> EntityId {
        self.world
            .get_resource_or_insert_with(IdAllocator::default)
            .allocate()
    }

    /// Prépare la création d'une entité sous un ID réservé par [`Tx::reserve`].
    pub fn create_as(&mut self, id: EntityId, components: Vec<Box<dyn Staged>>) {
        self.writes.push(Write::Create { id, components });
    }

    /// Prépare la suppression d'une entité.
    ///
    /// # Errors
    /// [`GameplayError::NoEntity`] si l'entité n'existe pas.
    pub fn delete(&mut self, id: EntityId) -> GameResult<()> {
        self.check(id)?;
        self.writes.push(Write::Delete { id });
        Ok(())
    }

    /// Prépare l'écriture d'un fichier de données (chemin déjà vérifié par l'appelant).
    pub fn write_file(&mut self, path: PathBuf, contents: Vec<u8>) {
        self.writes.push(Write::File {
            path,
            contents: Some(contents),
        });
    }

    /// IDs des entités portant `T` (monde + créations en attente − suppressions), triés.
    pub fn ids_with<T: GameComponent>(&mut self) -> Vec<EntityId> {
        let mut query = self.world.query::<(&EntityId, &T)>();
        let mut ids: Vec<EntityId> = query.iter(self.world).map(|(id, _)| *id).collect();
        for w in &self.writes {
            match w {
                Write::Create { id, components }
                    if components.iter().any(|c| c.name() == T::NAME) =>
                {
                    ids.push(*id);
                }
                Write::Set { id, value } if value.name() == T::NAME => ids.push(*id),
                _ => {}
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if matches!(self.get::<T>(id), Ok(Some(_))) {
                out.push(id);
            }
        }
        out
    }

    /// Entité unique portant `T` (registre global : grand livre, hôtel des ventes…),
    /// créée avec `T::default()` si elle n'existe pas encore.
    pub fn singleton<T: GameComponent + Default>(&mut self) -> EntityId {
        if let Some(id) = self.ids_with::<T>().first() {
            return *id;
        }
        self.create(vec![staged(Name(T::NAME.to_owned())), staged(T::default())])
    }

    /// Exécute une étape facultative : si elle échoue, ses écritures et ses évènements sont
    /// oubliés, et le reste de la transaction continue (récompense qui ne rentre pas, joueur
    /// parti…).
    ///
    /// # Errors
    /// L'erreur de l'étape, pour information.
    pub fn attempt<T>(&mut self, step: impl FnOnce(&mut Self) -> GameResult<T>) -> GameResult<T> {
        let (writes, events) = (self.writes.len(), self.events.len());
        let result = step(self);
        if result.is_err() {
            self.writes.truncate(writes);
            self.events.truncate(events);
        }
        result
    }

    /// Annonce un évènement de gameplay (publié seulement si l'action réussit).
    pub fn emit(&mut self, kind: &str, data: Value) {
        let tick = self.tick();
        self.events.push(GameEvent {
            seq: 0,
            tick,
            kind: kind.to_owned(),
            data,
        });
    }

    /// Termine la transaction : écritures et évènements à appliquer.
    #[must_use]
    pub fn finish(self) -> Pending {
        Pending {
            label: self.label,
            writes: self.writes,
            events: self.events,
        }
    }
}

/// Écritures d'une transaction réussie, pas encore appliquées.
pub struct Pending {
    label: String,
    writes: Vec<Write>,
    events: Vec<GameEvent>,
}

impl Pending {
    /// Vrai si l'action ne modifie rien.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.writes.is_empty()
    }

    /// Applique directement (scripts, systèmes) : composants typés, sans historique.
    ///
    /// # Errors
    /// Entité disparue entre-temps (ne devrait pas arriver sur le fil du moteur).
    pub fn apply(self, world: &mut World, registry: &ComponentRegistry) -> GameResult<()> {
        for w in self.writes {
            match w {
                Write::Set { id, value } => {
                    let e = find_entity(world, id).ok_or(GameplayError::NoEntity { id: id.0 })?;
                    let mut entity = world.entity_mut(e);
                    value.insert_into(&mut entity);
                }
                Write::Remove { id, name } => {
                    let e = find_entity(world, id).ok_or(GameplayError::NoEntity { id: id.0 })?;
                    let mut entity = world.entity_mut(e);
                    registry
                        .remove(&mut entity, name)
                        .map_err(|err| GameplayError::refused(err.to_string()))?;
                }
                other => {
                    if let Some(cmd) = write_command(other) {
                        cmd.apply(world, registry)
                            .map_err(|err| GameplayError::refused(err.to_string()))?;
                    }
                }
            }
        }
        publish(world, self.events);
        Ok(())
    }

    /// Commande annulable équivalente (`None` si rien ne change), et évènements à publier
    /// avec [`publish`] une fois la commande exécutée.
    #[must_use]
    pub fn into_command(self) -> (Option<Command>, Vec<GameEvent>) {
        let commands: Vec<Command> = self.writes.into_iter().filter_map(write_command).collect();
        let command = match commands.len() {
            0 => None,
            _ => Some(Command::Batch {
                label: self.label,
                commands,
            }),
        };
        (command, self.events)
    }
}

fn write_command(w: Write) -> Option<Command> {
    Some(match w {
        Write::Set { id, value } => Command::SetComponent {
            id,
            name: value.name().to_owned(),
            value: value.to_json(),
        },
        Write::Remove { id, name } => Command::RemoveComponent {
            id,
            name: name.to_owned(),
        },
        Write::Create { id, components } => {
            let components: SerializedComponents = components
                .iter()
                .map(|c| (c.name().to_owned(), c.to_json()))
                .collect();
            Command::CreateEntity {
                id: Some(id),
                components,
                scene_order: None,
            }
        }
        Write::Delete { id } => Command::DeleteEntity { id },
        Write::File { path, contents } => Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents,
        },
    })
}

/// Publie des évènements dans [`GameEvents`].
pub fn publish(world: &mut World, events: Vec<GameEvent>) {
    if events.is_empty() {
        return;
    }
    let mut log = world.get_resource_or_insert_with(GameEvents::default);
    for e in events {
        log.push(e);
    }
}

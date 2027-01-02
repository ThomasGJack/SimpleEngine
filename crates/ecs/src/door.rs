//! La porte unique vers l'ECS (phase 218).
//!
//! Le moteur ne connaît l'ECS que par `se_ecs` : `use se_ecs::world::World;`,
//! `use se_ecs::component::Component;`… Ce fichier est le seul à nommer l'ECS d'origine, donc le
//! seul à changer si une autre brique le remplace. Le test `une_seule_porte` refuse toute autre
//! mention dans le dépôt.
//!
//! Chaque dérivation est la nôtre (`se_ecs_derive`) : dans un module, le nom écrit en toutes
//! lettres passe avant celui apporté par `*`. Celles d'origine cherchent leur propre crate dans
//! les dépendances et ne marcheraient pas ailleurs qu'ici.
//!
//! Absents exprès : le nom, la hiérarchie et les modèles d'entités d'origine. Le moteur a les
//! siens ([`crate::Name`], [`crate::Parent`], `.seprefab`).

/// Ensembles de composants : le numéro de celui d'une entité change dès qu'elle en gagne ou en perd un.
pub mod archetype {
    pub use bevy_ecs::archetype::{Archetype, ArchetypeId};
}

/// Lots de composants posés ou retirés ensemble.
pub mod bundle {
    pub use bevy_ecs::bundle::*;
    pub use se_ecs_derive::Bundle;
}

/// Savoir ce qui a changé, et depuis quand.
pub mod change_detection {
    pub use bevy_ecs::change_detection::*;
}

/// Composants : les données posées sur les entités.
pub mod component {
    pub use bevy_ecs::component::*;
    pub use se_ecs_derive::Component;
}

/// Entités.
pub mod entity {
    pub use bevy_ecs::entity::*;
    pub use se_ecs_derive::MapEntities;
}

/// Erreurs rendues par un système, et qui les reçoit.
pub mod error {
    pub use bevy_ecs::error::{
        BevyError as SystemError, ErrorContext, FallbackErrorHandler, Result, Severity,
    };
}

/// Événements traités tout de suite par les observateurs.
pub mod event {
    pub use bevy_ecs::event::*;
    pub use se_ecs_derive::{EntityEvent, Event};
}

/// Vie d'un composant : fonctions appelées à l'ajout, au retrait…, et composants retirés.
pub mod lifecycle {
    pub use bevy_ecs::lifecycle::*;
}

/// Messages gardés en file, lus plus tard par les systèmes.
pub mod message {
    pub use bevy_ecs::message::*;
    pub use se_ecs_derive::Message;
}

/// Observateurs d'événements.
pub mod observer {
    pub use bevy_ecs::observer::*;
}

/// Requêtes et filtres.
pub mod query {
    pub use bevy_ecs::query::*;
    pub use se_ecs_derive::{QueryData, QueryFilter};
}

/// Liens entre entités.
pub mod relationship {
    pub use bevy_ecs::relationship::*;
}

/// Ressources : une seule valeur par monde.
pub mod resource {
    pub use bevy_ecs::resource::*;
    pub use se_ecs_derive::Resource;
}

/// Étapes, ordre et exécution des systèmes.
pub mod schedule {
    pub use bevy_ecs::schedule::*;
    /// Hachage des ensembles que reçoit une passe d'ordonnancement ([`ScheduleBuildPass`]).
    pub use bevy_platform::hash::FixedHasher;
    pub use se_ecs_derive::{ScheduleLabel, SystemSet};

    /// Taille de la réserve de fils des systèmes, pour les bancs de mesure. À appeler avant le
    /// premier tick : la réserve se crée une fois par programme (tous les cœurs par défaut).
    /// Rend le nombre de fils en place.
    #[cfg(feature = "multi_threaded")]
    pub fn init_system_threads(threads: usize) -> usize {
        bevy_tasks::ComputeTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new()
                .num_threads(threads.max(1))
                .build()
        })
        .thread_num()
    }

    /// Lance les fils des systèmes, un par cœur comme par défaut, en exécutant `first` au début
    /// de chacun. Sans effet s'ils tournent déjà.
    #[cfg(feature = "multi_threaded")]
    pub fn start_system_threads(first: fn()) {
        bevy_tasks::ComputeTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new()
                .on_thread_spawn(first)
                .build()
        });
    }
}

/// Rangement des composants en mémoire.
pub mod storage {
    pub use bevy_ecs::storage::*;
}

/// Systèmes et leurs paramètres.
pub mod system {
    pub use bevy_ecs::system::*;
    pub use se_ecs_derive::SystemParam;
}

/// Le monde : toutes les entités, composants et ressources.
pub mod world {
    pub use bevy_ecs::world::*;
    pub use se_ecs_derive::FromWorld;
}

/// L'essentiel, pour `use se_ecs::prelude::*;`.
pub mod prelude {
    pub use super::bundle::Bundle;
    pub use super::change_detection::{DetectChanges, DetectChangesMut, Mut, Ref};
    pub use super::component::Component;
    pub use super::entity::Entity;
    pub use super::event::Event;
    pub use super::lifecycle::{Add, Discard, Insert, Remove, RemovedComponents};
    pub use super::message::{Message, MessageReader, MessageWriter, Messages};
    pub use super::observer::{Observer, On};
    pub use super::query::{Added, AnyOf, Changed, Has, Or, QueryState, With, Without};
    pub use super::resource::Resource;
    pub use super::schedule::{IntoScheduleConfigs, Schedule, ScheduleLabel, SystemSet};
    pub use super::system::{
        Commands, In, IntoSystem, Local, ParamSet, Query, Res, ResMut, Single, System,
    };
    pub use super::world::{EntityMut, EntityRef, EntityWorldMut, FromWorld, World};
}

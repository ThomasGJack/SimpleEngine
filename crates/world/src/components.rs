//! Composants du streaming de monde : carte, instance, intérieur, ID stable, sources.
//!
//! Une entité vit dans un **espace** ([`Space`]) = carte + instance + intérieur. Un composant
//! absent vaut 0 : carte par défaut, monde ouvert (pas d'instance), extérieur. Deux entités
//! ne se « voient » (requêtes, visibilité, réseau) que si elles sont dans le même espace.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::{ComponentRegistry, EcsError, Transform, Transform3d};
use serde::{Deserialize, Serialize};

/// Carte sur laquelle vit l'entité (plusieurs cartes par serveur). 0 = carte par défaut.
#[derive(
    Component,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
)]
#[serde(transparent)]
pub struct MapId(pub u32);

/// Instance (copie isolée d'un modèle de carte : donjon, appartement). 0 = monde ouvert.
#[derive(
    Component,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
)]
#[serde(transparent)]
pub struct InstanceId(pub u32);

/// Intérieur (maison, magasin) dans lequel se trouve l'entité. 0 = extérieur.
#[derive(
    Component,
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
)]
#[serde(transparent)]
pub struct InteriorId(pub u32);

/// ID stable d'une entité streamée, écrit dans les fichiers de tuile. À la création, le
/// streamer donne à l'entité l'[`se_command::EntityId`] correspondant (décalé pour une
/// instance) : décharger puis recharger une tuile redonne les mêmes IDs.
///
/// Une entité créée en jeu avec `"WorldId": 0` est **adoptée** par la tuile sous elle : elle
/// sera sauvegardée et streamée comme les autres (ex. construction d'un joueur).
#[derive(
    Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct WorldId(pub u64);

/// Fait de l'entité une source de streaming (joueur, caméra) : les tuiles autour d'elle
/// sont chargées. Côté serveur : une par joueur. Position lue dans `Transform3d` (X, Z) ou
/// `Transform` (X, Y) ; espace lu dans `MapId` / `InstanceId` / `InteriorId`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamingSource {
    /// Multiplie le rayon de chargement de la carte (1 = défaut ; ex. 1.5 pour un véhicule).
    pub radius_scale: f32,
}

/// Poignée d'instance : une entité portant ce composant **demande** une instance du modèle
/// `template` de la carte `map` (0 = carte par défaut). Le streamer la crée et pose
/// l'`InstanceId` obtenu sur l'entité ; supprimer l'entité détruit l'instance. Ainsi
/// créer / supprimer une instance passe par `Command` (annulable) et l'état reste dans l'ECS.
#[derive(Component, Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldInstance {
    /// Carte qui déclare le modèle (0 = carte par défaut).
    pub map: u32,
    /// Nom du modèle (`instance_templates` du `.seworld`).
    pub template: String,
}

/// Entité chargée mais inactive : intérieur préchargé où personne n'est encore entré.
/// Le rendu, la physique et le réseau doivent filtrer `Without<Dormant>`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dormant;

/// Appartenance d'une entité à une cellule streamée (interne au streamer, jamais sauvegardé).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileMember {
    /// `false` pour le contenu régénérable (ex. morceau de terrain) : jamais sauvegardé.
    pub persistent: bool,
}

/// Carte + instance + intérieur d'une entité.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize)]
pub struct Space {
    /// Carte.
    pub map: u32,
    /// Instance (0 = monde ouvert).
    pub instance: u32,
    /// Intérieur (0 = extérieur).
    pub interior: u32,
}

impl Space {
    /// Espace de `entity` (composants absents = 0).
    #[must_use]
    pub fn of(world: &World, entity: Entity) -> Self {
        Self {
            map: world.get::<MapId>(entity).map_or(0, |m| m.0),
            instance: world.get::<InstanceId>(entity).map_or(0, |i| i.0),
            interior: world.get::<InteriorId>(entity).map_or(0, |i| i.0),
        }
    }

    /// `true` si une entité de `self` peut voir une entité de `other` (même carte, même
    /// instance, même intérieur). Filtre à brancher dans l'AOI réseau et le rendu.
    #[must_use]
    pub fn sees(self, other: Self) -> bool {
        self == other
    }
}

/// Entités (non dormantes) de l'espace `space` : requête filtrée par carte + instance +
/// intérieur.
#[must_use]
pub fn entities_in_space(world: &mut World, space: Space) -> Vec<Entity> {
    let mut query = world.query::<(
        Entity,
        Option<&MapId>,
        Option<&InstanceId>,
        Option<&InteriorId>,
        Option<&Dormant>,
    )>();
    query
        .iter(world)
        .filter(|(_, m, i, r, d)| {
            d.is_none()
                && m.map_or(0, |m| m.0) == space.map
                && i.map_or(0, |i| i.0) == space.instance
                && r.map_or(0, |r| r.0) == space.interior
        })
        .map(|(e, ..)| e)
        .collect()
}

/// Position au sol d'une entité : `Transform3d` → (X, Z), sinon `Transform` → (X, Y).
#[must_use]
pub fn ground_position(world: &World, entity: Entity) -> Option<Vec2> {
    if let Some(t) = world.get::<Transform3d>(entity) {
        return Some(Vec2::new(t.translation.x, t.translation.z));
    }
    world.get::<Transform>(entity).map(|t| t.translation)
}

/// Position au sol lue dans des composants sérialisés (mêmes règles que
/// [`ground_position`]).
#[must_use]
pub fn ground_position_of(components: &se_ecs::SerializedComponents) -> Option<Vec2> {
    let coord = |v: &serde_json::Value, i: usize| v.get(i).and_then(serde_json::Value::as_f64);
    if let Some(t) = components
        .get("Transform3d")
        .and_then(|t| t.get("translation"))
    {
        return Some(Vec2::new(coord(t, 0)? as f32, coord(t, 2)? as f32));
    }
    let t = components.get("Transform")?.get("translation")?;
    Some(Vec2::new(coord(t, 0)? as f32, coord(t, 1)? as f32))
}

/// Enregistre `MapId`, `InstanceId`, `InteriorId`, `WorldId`, `StreamingSource` et
/// `WorldInstance` (déjà
/// enregistrés : ignorés).
///
/// # Errors
/// Aucune en pratique (les doublons sont ignorés) ; gardé pour l'uniformité avec les autres
/// crates.
pub fn register_world_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("MapId") {
        registry.register::<MapId>("MapId")?;
    }
    if !registry.contains("InstanceId") {
        registry.register::<InstanceId>("InstanceId")?;
    }
    if !registry.contains("InteriorId") {
        registry.register::<InteriorId>("InteriorId")?;
    }
    if !registry.contains("WorldId") {
        registry.register::<WorldId>("WorldId")?;
    }
    if !registry.contains("StreamingSource") {
        registry.register::<StreamingSource>("StreamingSource")?;
    }
    if !registry.contains("WorldInstance") {
        registry.register::<WorldInstance>("WorldInstance")?;
    }
    Ok(())
}

/// Noms des composants d'espace : ils sont implicites dans une tuile (déduits de la carte et
/// de l'instance), donc retirés avant sauvegarde.
pub(crate) const SPACE_COMPONENTS: [&str; 3] = ["MapId", "InstanceId", "InteriorId"];

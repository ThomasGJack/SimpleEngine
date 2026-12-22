//! « Mets cette caisse en chêne » (phase 152) : une seule commande annulable, partagée par
//! l'éditeur, le MCP et Luau.

use std::path::Path;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_matter::{Library, MatterError, ObjectPlan};

use crate::{Command, CommandError, EntityId, entity_by_id};

/// Ressource ECS : matériaux du moteur et du projet (`<assets>/materials/*.semat`).
#[derive(Resource, Debug, Clone)]
pub struct MatterLibrary(pub Library);

impl MatterLibrary {
    /// Lit ou relit la bibliothèque d'un projet et la range dans le monde.
    ///
    /// # Errors
    /// Fichier `.semat` invalide : l'ancienne bibliothèque est gardée.
    pub fn load(world: &mut World, assets: &Path) -> Result<(), MatterError> {
        let library = Library::for_assets(assets)?;
        world.insert_resource(Self(library));
        Ok(())
    }

    /// Bibliothèque du monde, ou celle du moteur si aucun projet n'est chargé.
    ///
    /// # Errors
    /// Données du moteur invalides (couvert par les tests de `se_matter`).
    pub fn of(world: &World) -> Result<Library, MatterError> {
        match world.get_resource::<Self>() {
            Some(library) => Ok(library.0.clone()),
            None => Library::builtin().cloned(),
        }
    }
}

/// Matière demandée pour un objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatterRequest<'a> {
    /// Nom du matériau, en français ou en anglais.
    pub material: &'a str,
    /// Finition, sinon celle du matériau.
    pub finish: Option<&'a str>,
    /// Surface mouillée.
    pub wet: bool,
}

/// Prépare le lot qui change la matière d'une entité : poids, frottement, rebond, son, aspect.
///
/// Les composants que ce moteur n'a pas enregistrés (le son sur un serveur) sont laissés de côté.
///
/// # Errors
/// Entité, matériau ou finition introuvables.
pub fn matter_command(
    world: &mut World,
    registry: &ComponentRegistry,
    library: &Library,
    id: EntityId,
    request: MatterRequest<'_>,
) -> Result<(Command, ObjectPlan), CommandError> {
    let entity = entity_by_id(world, id)?;
    let present = registry
        .serialize_entity(world, entity)?
        .into_iter()
        .collect();
    let mut plan = se_matter::plan_object(
        library,
        &present,
        request.material,
        request.finish,
        request.wet,
    )
    .map_err(|e| CommandError::Ecs(e.to_string()))?;
    plan.components.retain(|(name, _)| registry.contains(name));
    let commands = plan
        .components
        .iter()
        .map(|(name, value)| Command::SetComponent {
            id,
            name: (*name).to_owned(),
            value: value.clone(),
        })
        .collect();
    let label = format!("matière « {} » sur l'entité {id}", plan.material);
    Ok((Command::Batch { label, commands }, plan))
}

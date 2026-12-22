//! Composant ECS « Terrain » : relie une entité à un fichier `.seterrain`.

use bevy_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

use crate::wear::{TERRAIN_WEAR, TerrainWear};

/// Entité racine d'un terrain (nom de composant : « Terrain »). Les morceaux affichés sont
/// des entités `Model3d` séparées, créées par l'outil MCP `terrain_bake`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainComponent {
    /// Chemin du `.seterrain` (ou du `.serelief`, phase 83), relatif au dossier d'assets.
    pub path: String,
    /// Taille des morceaux cuits (m).
    #[serde(default = "default_chunk")]
    pub chunk_size: f32,
    /// Niveau de détail affiché (0 = le plus fin).
    #[serde(default)]
    pub lod: u32,
}

fn default_chunk() -> f32 {
    256.0
}

/// Nom du composant dans le registre.
pub const TERRAIN_COMPONENT: &str = "Terrain";

/// Enregistre les composants « Terrain » et « `TerrainWear` » (sans erreur s'il l'est déjà).
///
/// # Errors
/// Conflit de nom avec un autre type.
pub fn register_terrain_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains(TERRAIN_COMPONENT) {
        return Ok(());
    }
    registry.register::<TerrainComponent>(TERRAIN_COMPONENT)?;
    registry.register::<TerrainWear>(TERRAIN_WEAR)
}

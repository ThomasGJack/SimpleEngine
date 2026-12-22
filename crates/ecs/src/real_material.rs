use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Matière réelle d'une entité (phase 152) : nom dans la bibliothèque `se_matter`.
///
/// Poids, frottement, rebond, son et aspect en découlent : l'outil MCP `matter_apply`, la
/// fonction Luau `material.apply` et l'inspecteur de l'éditeur écrivent les composants
/// `Collider3d`, `AudioOccluder` et `Material3d` d'un coup. Ce composant garde le choix,
/// pour la destruction, la chaleur et les autres systèmes qui lisent la matière.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealMaterial {
    /// Identifiant du matériau (`steel`, `wood_oak_white_white`).
    pub material: String,
    /// Finition (`polished`, `rusted`…).
    #[serde(default = "RealMaterial::default_finish")]
    pub finish: String,
    /// Surface mouillée.
    #[serde(default)]
    pub wet: bool,
}

impl RealMaterial {
    fn default_finish() -> String {
        "raw".to_owned()
    }
}

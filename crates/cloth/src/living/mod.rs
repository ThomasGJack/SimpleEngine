//! Tissu vivant (phase 189) : étoffes réelles, air relatif, contact avec la vraie peau.
//!
//! Le calcul avance par petits pas de [`STEP`] (« small steps », Macklin et al., 2019). À chaque
//! pas : poids, air et pliage poussent les sommets ; l'étirement de chaque triangle (Saint-Venant
//! Kirchhoff, chaîne et trame séparées) est résolu lot par lot ; puis le tissu est tenu hors du
//! corps, des autres couches et de lui-même, avec frottement.
//!
//! [`Loom`] est le calcul sur processeur, la référence ; la carte graphique fait les mêmes
//! étapes.

mod body;
mod cpu;

mod gpu;
mod shape;
mod tailor;
pub mod trial;
mod wear;

pub use body::{Body, bone_of, nearest};
pub use cpu::{Breeze, Loom, Piece, Pose, STEP};
pub use gpu::{Drive, GpuLoom, OutfitId, Output, PieceState, StageCost};
pub use se_ecs::{FABRICS, Fabric, FabricInfo};
pub use shape::{BLOCK, BUCKLED, Cut, Fold, Links, Mesh, Panel, Shape, sheet};
pub use tailor::{DRESSING, Fitting, Mannequin, tailor};
pub use wear::Wear;

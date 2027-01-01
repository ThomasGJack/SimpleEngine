//! Caméra du joueur, la même en solo, en ligne et dans les jeux de voiture.
//!
//! - [`rig`] : calcul pur de la pose, à partir de l'état du joueur et d'une fonction de rayon.
//!   Le résultat ne dépend pas du nombre d'images par seconde.
//! - [`options`] : choix du joueur lus dans les écrans du jeu (`options.camera.*`).
//! - [`solo`] : système à pas fixe qui tient la caméra d'un jeu en solo.
//! - [`live`] : à chaque image, tourne la vue avec ce que la souris a fait depuis le dernier tick.
//! - [`sight`] : rayon dans le monde physique.
//!
//! Les réglages d'un jeu sont le composant [`se_ecs::PlayerCamera`].

pub mod live;
pub mod options;
pub mod rig;
pub mod sight;
pub mod solo;

pub use options::CameraOptions;
pub use rig::{CameraPose, CameraRig, Look, Subject, SubjectKind};
pub use solo::install;

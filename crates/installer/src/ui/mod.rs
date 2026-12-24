//! Interface de SimpleEngine Setup, dessinée en rendu logiciel (thème Forge Doux).
//!
//! - [`paint`] : peintre `tiny-skia` (formes arrondies, texte `ab_glyph`, images) ;
//! - [`theme`] : couleurs et constantes du thème ;
//! - [`model`] : état de l'interface et actions (sans effet de bord) ;
//! - [`fx`] : animations (entrées, survols, fondus, étincelles) ;
//! - [`home`] : l'**Accueil**, première page du moteur (mise à jour, ouvrir, projets récents) ;
//! - [`screens`] : les écrans **Braise** (installation en un clic), **Atelier** (vitrine
//!   pendant la copie) et **Hub** (versions, mises à jour, réparation, désinstallation) ;
//! - [`projects`] : nouveau projet et projets récents ;
//! - [`app`] : la fenêtre `winit` + `softbuffer` et les tâches de fond.
//!
//! Les écrans sont des fonctions pures du modèle : les tests les rendent en PNG sans fenêtre.

pub mod app;
pub mod demo;
pub mod fx;
mod home;
pub mod model;
pub mod paint;
pub mod projects;
pub mod screens;
pub mod theme;

/// Taille logique de la fenêtre (pixels CSS, multipliés par l'échelle de l'écran).
pub const WIDTH: f32 = 880.0;
/// Hauteur logique de la fenêtre.
pub const HEIGHT: f32 = 560.0;

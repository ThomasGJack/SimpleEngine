//! Bâtiments calculés comme des structures (phase 160).
//!
//! - [`law`] : ce que porte une section, d'après sa matière ;
//! - [`shape`] : découpe des éléments en cellules et surfaces de contact ;
//! - [`matrix`] : résolution de l'équilibre ;
//! - [`model`] : un bâtiment, ses joints, ses rotules et ses ruptures ;
//! - [`bent`] : forme d'un élément de métal plié ;
//! - [`blast`] : effort d'une explosion sur les éléments ;
//! - [`build`] : créer, régler, réparer et décrire des éléments et des immeubles ;
//! - [`pieces`] : rendre porteuses les constructions des joueurs ;
//! - [`step`] : le lien avec l'ECS, à chaque tick.

pub mod bent;
pub mod blast;
pub mod build;
pub mod law;
pub mod matrix;
pub mod model;
pub mod pieces;
pub mod shape;
pub mod step;

pub use step::bearing;
pub(crate) use step::{bends, bends_here, blow, fold, install, withstands};

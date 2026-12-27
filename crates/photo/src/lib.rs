//! `se_photo` — phase 216 : une photo devient un objet du jeu.
//!
//! Une photo donne une forme entière devinée ; huit photos ou plus, prises tout autour, donnent une
//! forme mesurée. L'objet a sa taille réelle, sa matière, son poids, sa texture sans la lumière de la
//! pièce et ses niveaux de détail. Tout le calcul reste sur la machine.
//!
//! - [`maker::make`] : des photos à l'objet, avec [`maker::scale_from_text`] pour la taille ;
//! - [`fetch::Store`] : les trois modèles facultatifs, téléchargés seulement sur demande ;
//! - [`chain::measured`] : la forme mesurée ([`shape`]) et sa texture ([`skin`]) ;
//! - [`guess::guessed`] : la forme devinée d'après une seule photo ;
//! - [`know::Knowledge`] : matière, genre d'objet, avertissements (personne, marque, œuvre) ;
//! - [`nn`] et [`nets`] : les réseaux, écrits une fois, sur carte graphique ou processeur ;
//! - [`studio`] : photos simulées d'un objet connu, pour mesurer la justesse de tout le reste.

pub mod chain;
pub mod cut;
mod error;
pub mod fetch;
pub mod geom;
pub mod guess;
pub mod know;
pub mod maker;
pub mod nets;
pub mod nn;
mod picture;
pub mod seat;
pub mod shape;
pub mod sheet;
pub mod skin;
pub mod studio;

pub use error::PhotoError;
pub use picture::{Picture, WORK_SIZE, to_linear, to_srgb};

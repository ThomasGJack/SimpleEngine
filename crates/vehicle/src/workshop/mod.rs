//! Atelier de véhicules (phase 166) : créer un véhicule en assemblant des pièces.
//!
//! - [`part`] : pièces et réglages ;
//! - [`design`] : plan, masse, centre de gravité, inertie, assemblage ;
//! - [`examples`] : un exemple par famille, point de départ de l'assistant ;
//! - [`describe`] : une phrase (« une berline de 1 500 kg à traction ») donne un plan ;
//! - [`land`] : deux-roues, remorques, trains, tourelle et bras (phase 167) ;
//! - [`shape`] : modèle 3D dessiné depuis les pièces ;
//! - [`edit`] : créer, régler, réparer, par commandes annulables ;
//! - [`convert`] : anciens véhicules traduits en pièces.

pub mod convert;
pub mod describe;
pub mod design;
pub mod edit;
pub mod examples;
pub mod land;
mod land_examples;
pub mod part;
pub mod shape;
mod shape_land;

pub use convert::convert;
pub use describe::describe;
pub use design::{Design, MassReport};
pub use edit::{Place, Wish, model_glb, model_path};
pub use examples::{CarSpec, EXAMPLES, Example, car, example};
pub use land::Towed;
pub use land_examples::{TRAILERS, trailer};
pub use part::{Part, PartKind, Setting};
pub use shape::glb;

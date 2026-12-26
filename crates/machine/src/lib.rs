//! `se_machine` — engrenages, courroies, grues, treuils, vérins et moteurs (phase 209).
#![forbid(unsafe_code)]

pub mod build;
pub mod contact;
pub mod laws;
pub mod machine;
pub mod recipes;
pub mod snap;
mod system;
pub mod train;
pub mod why;

pub use build::{Fault, Piece, Plant};
pub use machine::{Feed, Machine};
pub use system::{Machines, install_machines, machines_step, pieces};
pub use why::{MachineReport, PartReport};

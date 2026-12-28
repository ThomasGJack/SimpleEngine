//! `se_cloth` — tissu simulé pour les vêtements des personnages (phase 32), purement visuel,
//! calculé par chaque client (jamais par le serveur ni répliqué).
//!
//! Chaque sous-pas minimise l'énergie d'Euler implicite du tissu (inertie, étirement,
//! flexion, gravité, contact avec des capsules attachées aux os). Deux solveurs :
//!
//! - l'optimiseur appris **NeDO** (NVIDIA, Apache 2.0, voir `docs/nedo.md`) quand des poids
//!   `.senedo` sont chargés (convertis du checkpoint PyTorch par `tools/nedo/convert.py`) ;
//! - sinon une descente de gradient préconditionnée (repli « classique »).
//!
//! [`CpuCloth`] est la référence (f64) ; [`GpuCloth`] exécute les mêmes étapes en WGSL
//! (`cloth.wgsl`), sans addition atomique flottante (absente de WGSL) : les contributions des
//! faces sont rassemblées par sommet via des listes d'adjacence.

mod capsule;
mod cpu;
pub mod energy;
mod error;
mod gpu;
pub mod living;
mod mesh;
pub mod nedo;
mod params;

pub use capsule::{Capsule, MAX_CAPSULES};
pub use cpu::CpuCloth;
pub use error::ClothError;
pub use gpu::GpuCloth;
pub use mesh::{ClothModel, Csr};
pub use nedo::{NedoHistory, NedoOutput, NedoWeights, forward_cpu};
pub use params::{ClothAir, ClothParams, SolverKind};

//! Gaz, pression et pneumatique (phase 156).
//!
//! Chaque volume fermé ([`se_ecs::GasVolume`]) garde la masse et l'énergie de ses gaz ; la
//! pression s'en déduit par la loi des gaz réels de `se_matter`. Les ouvertures
//! ([`se_ecs::GasLink`]) les laissent passer, les vérins ([`se_ecs::GasPiston`]) changent la
//! pression en force, et une paroi trop faible cède avec une onde de choc.
//!
//! Le système tourne avant le vent et la physique 3D : il leur donne des forces, des moteurs de
//! glissière et des jets d'air ([`se_ecs::WindSource`]). L'état vit dans l'ECS ; [`GasReport`]
//! ne sert qu'à l'observer.
//!
//! Limites : un volume a une seule température et un mélange uniforme ; le gaz qui sort à l'air
//! libre disparaît ; l'eau n'entre pas par un trou ; un gaz qui se liquéfie ne rend pas sa
//! chaleur, donc une bouteille de propane ne givre pas quand elle se vide.

mod authoring;
mod blast;
mod flow;
mod network;
mod outside;
mod shell;
mod system;

pub use authoring::{
    BlastRequest, IgniteRequest, LinkRequest, PartRequest, PistonRequest, Plan, PumpRequest,
    ShellRequest, VolumeRequest, blast_command, describe_point, describe_state, ignite_command,
    link_command, piston_command, volume_command,
};
pub use blast::{Shock, TNT, shock};
pub use flow::{Jet, Upstream, exchange, gas_flow};
pub use network::{Cell, Flame, Opening, Passed, advance};
pub use outside::{
    AIR_MOLAR_MASS, AIR_TEMPERATURE, SEA_LEVEL, air_density, air_pressure, air_temperature,
};
pub use shell::{burst_pressure, collapse_pressure};
pub use system::{
    BlastHit, BlastReport, GasReport, LinkFlow, Surroundings, gas_step, install_gas, surroundings,
};

//! Vent réel (phase 158) : un champ calculé partout, le même pour le serveur et les clients.
//!
//! [`WindField`] donne le vent en tout point : vent moyen qui grandit avec la hauteur, rafales
//! emportées par le vent, abri derrière les murs et les collines, accélération entre les
//! immeubles, courants d'air par les ouvertures, ventilateurs, rotors et tornades. Les corps
//! dynamiques sont poussés par la loi de la traînée ([`Airfoil`]), sans réglage à la main.
//!
//! ```ignore
//! if let Some(wind) = world.get_resource::<se_wind::WindField>() {
//!     let air = wind.at(position); // m/s
//! }
//! ```
//!
//! L'état vit dans l'ECS : `Environment` (vent moyen, rafales, rugosité, chemin parcouru) et
//! `WindSource`. Les clients reçoivent ces composants et refont le même calcul.
//!
//! Limites : l'air qui tourne en rond derrière un mur est rendu par de l'air calme ; un objet
//! qui bouge n'abrite pas les autres ; les personnages ne sont pas poussés.

mod authoring;
mod drag;
mod field;
mod flow;
mod gust;
mod patch;
mod profile;
mod sound;
mod source;
mod system;

pub use authoring::{
    ClothRequest, Plan, SourceRequest, WindRequest, beaufort_speed, cloth_command, describe_at,
    describe_state, source_command, speed_beaufort, wind_command,
};
pub use drag::{AIR_DENSITY, AirPush, Airfoil};
pub use field::WindField;
pub use flow::FlowLimits;
pub use patch::WindPatch;
pub use profile::{gust_factor, height_factor};
pub use sound::{WindSound, leaves_near};
pub use source::{RotorWash, RotorWashes};
pub use system::{WindConfig, WindReport, install_wind, refresh_field, wind_step};

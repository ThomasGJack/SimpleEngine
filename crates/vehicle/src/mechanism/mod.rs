//! Mécanique visible d'une voiture : chaque pièce nommée du modèle bouge comme la vraie.
//!
//! Le modèle ne contient aucune animation. Les noms de ses objets disent leur rôle
//! ([`names`]), leur origine et leur Z local (Y dans le `.glb`) donnent leur axe ([`Rig`]), et
//! les poses se calculent à chaque image depuis l'état de la voiture ([`Mechanism`]) : le
//! vilebrequin suit le régime, la boîte le rapport engagé, la suspension la hauteur des roues.
//! Page de wiki : « Mécanique visible ».

pub mod motion;
pub mod names;
pub mod rig;
pub mod works;

pub use motion::{Around, Drive, Mechanism};
pub use names::{Part, part};
pub use rig::{Item, Rig};
pub use works::{Group, Works};

//! Accessibilité complète (phase 165) : ce que le moteur fait tout seul pour qu'un jeu soit
//! jouable par le plus de monde possible.
//!
//! - [`sounds`] : les sons importants montrés à l'écran, avec leur direction ;
//! - [`aim`] : l'aide à la visée, sur les cibles marquées `AimTarget` ;
//! - [`flash`] : les flashs dangereux (épilepsie photosensible) trouvés dans une suite d'images ;
//! - [`audit`] : la vérification d'un projet et la liste de ses défauts.
//!
//! Les commandes adaptées sont dans `se_input` ([`se_input::InputAssist`]), la lecture des
//! écrans dans `se_ui` ([`se_ui::reader`]), et le client relie le tout au jeu.

pub mod aim;
pub mod audit;
pub mod flash;
pub mod sounds;

pub use aim::{AimHelp, aim_help};
pub use audit::{Finding, Severity, audit_project};
pub use flash::{FlashAnalyzer, FlashKind, FlashReport};
pub use sounds::{SoundRadar, SoundSign};

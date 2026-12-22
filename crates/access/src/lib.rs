//! Accessibilité complète (phase 165) : ce que le moteur fait tout seul pour qu'un jeu soit
//! jouable par le plus de monde possible.
//!
//! - [`sounds`] : les sons importants montrés à l'écran, avec leur direction ;
//! - [`aim`] : l'aide à la visée, sur les cibles marquées `AimTarget` ;
//! - [`player`] : les réglages du joueur, la vitesse du jeu et la visée corrigée ;
//! - [`flash`] : les flashs dangereux (épilepsie photosensible) trouvés dans une suite d'images ;
//! - [`audit`] : la vérification d'un projet et la liste de ses défauts.
//!
//! - [`screen_reader`] : les écrans et les textes du jeu donnés au lecteur d'écran ;
//!
//! Les commandes adaptées sont dans `se_input` ([`se_input::InputAssist`]), la lecture des
//! écrans dans `se_ui` ([`se_ui::reader`]), et le client relie le tout au jeu.

pub mod aim;
pub mod audit;
pub mod flash;
pub mod player;
pub mod screen_reader;
pub mod sounds;

pub use aim::{AimHelp, aim_help};
pub use audit::{Finding, Severity, audit_project};
pub use flash::{FlashAnalyzer, FlashKind, FlashReport};
pub use player::{CommandSets, PlayerAssist, aim_moves, game_time, hold_actions, repeat_actions};
pub use screen_reader::{ReaderAction, ReaderActions, ReaderView, ScreenSpeech, SpokenHud, speech};
pub use sounds::{SoundRadar, SoundSign};

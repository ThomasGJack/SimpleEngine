//! Chat de SimpleEngine (phase 36).
//!
//! - [`command`] : ligne tapée → [`ChatLine`] (`/me`, `/do`, `/g`, `/guild`, `/w`, `/lang`,
//!   `/radio`, `/call`, `/hangup`, `/vc`, `/help`).
//! - [`hub`] : [`ChatHub`] côté serveur — proximité (grille AOI), global, guilde, privé,
//!   filtre, débit, historique, file de traduction IA, actions vocales.
//! - [`message`] : [`ChatMessage`] (JSON envoyé aux clients, affichage, texte des bulles).
//! - [`bubbles`] : [`BubbleBoard`] côté client.
//! - [`translate`] : trait [`Translator`], [`TranslationJob`].
//! - [`config`] : `chat.toml`, `chat_filter.json`.

pub mod bubbles;
pub mod command;
pub mod config;
mod error;
pub mod hub;
pub mod message;
pub mod translate;

pub use bubbles::{Bubble, BubbleBoard};
pub use command::{COMMANDS, ChatLine, parse_line};
pub use config::{CHAT_CONFIG_VERSION, CHAT_FILTER_VERSION, ChatConfig, ChatFilter};
pub use error::ChatError;
pub use hub::{ChatHub, ChatMember, ChatStats, Outgoing, VoiceAction};
pub use message::{ChatChannel, ChatKind, ChatMessage};
pub use translate::{GlossaryTranslator, TranslationJob, Translator};

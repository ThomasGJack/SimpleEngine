//! Jouer entre amis par un code : « Inviter » donne six caractères, l'ami les tape, la partie
//! s'ouvre. Pas de port à ouvrir, pas d'adresse à donner.
//!
//! - [`code`] : le code, le lien et le QR code ;
//! - [`crypto`] : tout est chiffré de moteur à moteur, le relais compris ne lit rien ;
//! - [`relay`] : met en relation par code, transporte ce qui ne passe pas en direct, désigne le
//!   prochain hôte ;
//! - [`limits`] : un code ne se devine pas en essayant ;
//! - [`peer`] : l'hôte et ses invités, le passage du relais au direct et retour.
//!
//! Ces modules ne touchent ni au réseau ni à l'horloge : les essais simulent huit sortes de
//! réseaux et des heures de partie sans attendre.
#![warn(missing_docs)]

pub mod arq;
pub mod code;
pub mod crypto;
mod error;
pub mod limits;
mod link;
pub mod peer;
pub mod relay;
mod tunnel;
pub mod wire;

pub use code::{Invitation, InviteCode, LinkSecret};
pub use error::InviteError;
pub use wire::{RoomKind, Ticket};

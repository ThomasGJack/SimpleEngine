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
//! - [`service`] : tout cela dans un fil, prêt pour un jeu ; [`server`] : le relais public.
//!
//! Hors `service` et `server`, ces modules ne touchent ni au réseau ni à l'horloge : les essais simulent huit sortes de
//! réseaux et des heures de partie sans attendre.
#![warn(missing_docs)]

pub mod address;
pub mod arq;
mod bulk;
#[cfg(feature = "native")]
mod carrier;
pub mod code;
#[cfg(feature = "native")]
mod copy;
pub mod crypto;
mod error;
#[cfg(feature = "native")]
mod lan;
pub mod limits;
mod link;
pub mod peer;
#[cfg(feature = "native")]
pub mod pipe;
pub mod relay;
#[cfg(feature = "relay")]
pub mod server;
#[cfg(feature = "native")]
pub mod service;
mod tunnel;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
mod websocket;
/// Une page n'ouvre pas de connexion elle-même (phase 214).
#[cfg(all(feature = "native", target_arch = "wasm32"))]
mod websocket {
    use std::sync::mpsc::Receiver;

    pub(crate) fn run(
        _url: &str,
        _outgoing: &Receiver<Vec<u8>>,
        _up: impl FnOnce(),
        _read: impl Fn(Vec<u8>),
    ) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}
pub mod wire;

pub use address::RelayAddress;
pub use code::{Invitation, InviteCode, LinkSecret, qr};
pub use error::InviteError;
pub use peer::{GuestInfo, GuestState, Handover, HostEvent, Table};
#[cfg(feature = "native")]
pub use pipe::{GuestPipe, HostPipe};
#[cfg(feature = "native")]
pub use service::{GuestService, HostService, Settings};
pub use wire::{RoomKind, Ticket};

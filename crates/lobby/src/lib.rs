//! Lobby SimpleEngine (phase 37) : comptes, liste de serveurs, favoris, liste blanche,
//! file d'attente, Steam Datagram Relay.
//!
//! - [`account`] : identifiant stable `fournisseur:id`, preuve jointe au `hello`,
//!   fournisseurs ([`DevProvider`], [`discord::DiscordProvider`], [`steam`]) et
//!   [`Authenticator`] (vérification sur un fil dédié).
//! - [`discord`] : OAuth2 (URL d'autorisation, échange du code, `/users/@me`).
//! - [`steam`] : ticket de session (API Web ou SDK derrière la feature `steam`), App ID 480.
//! - [`master`] : serveur maître HTTP, registre avec expiration, filtres, client et
//!   [`master::Registrar`] (battements de cœur).
//! - [`favorites`] : favoris du joueur ; [`whitelist`] : liste blanche du serveur.
//! - [`queue`] : file d'attente ordonnée (prioritaires d'abord, puis ordre d'arrivée).
//! - [`relay`] : transport UDP / Steam Datagram Relay.
//! - [`http`] : client HTTP injectable (`ureq` ou faux client de test).
//!
//! La logique qui branche tout ça sur les connexions vit dans `se_net` (`NetServer`).

pub mod account;
pub mod config;
pub mod discord;
pub mod error;
pub mod favorites;
pub mod http;
pub mod master;
pub mod queue;
pub mod relay;
pub mod steam;
pub mod whitelist;

pub use account::{
    Account, AccountId, AccountProof, Accounts, AuthOutcome, Authenticator, DevProvider,
    IdentityProvider,
};
pub use config::{KNOWN_PROVIDERS, LobbyConfig, build_accounts};
pub use error::LobbyError;
pub use favorites::{FAVORITES_FILE, Favorite, Favorites};
pub use http::{HttpClient, HttpResponse, UreqHttp};
pub use master::{
    MasterClient, MasterServer, RegisterStatus, Registrar, ServerEntry, ServerFilter, ServerInfo,
    ServerList, ServerRegistry,
};
pub use queue::{JoinQueue, QueueEntry};
pub use relay::{TransportKind, relay_addr, steam_id_of};
pub use steam::STEAM_TEST_APP_ID;
pub use whitelist::{Whitelist, WhitelistCheck};

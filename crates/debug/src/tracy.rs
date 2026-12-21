//! Intégration Tracy (feature `tracy`).
//!
//! Avec la feature, chaque portée du profileur ouvre aussi un `tracing::span`. [`init`]
//! branche ces spans sur le client Tracy : lancer l'application, puis ouvrir le profileur
//! Tracy (<https://github.com/wolfpld/tracy>) et cliquer « Connect ».

use tracing_subscriber::layer::SubscriberExt;

/// Branche `tracing` sur Tracy. Sans effet si un autre abonné est déjà installé.
pub fn init() -> bool {
    let subscriber = tracing_subscriber::registry().with(tracing_tracy::TracyLayer::default());
    tracing::subscriber::set_global_default(subscriber).is_ok()
}

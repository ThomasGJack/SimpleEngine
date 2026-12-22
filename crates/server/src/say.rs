//! Messages du serveur : sortie standard, ou sortie d'erreur quand la première est réservée au
//! protocole MCP (`--mcp-stdio`), où la moindre ligne de texte coupe la connexion de l'IA.

use std::sync::atomic::{AtomicBool, Ordering};

static STDOUT_RESERVED: AtomicBool = AtomicBool::new(false);

/// Réserve la sortie standard au protocole MCP : les messages passent sur la sortie d'erreur.
pub fn reserve_stdout() {
    STDOUT_RESERVED.store(true, Ordering::Relaxed);
}

/// `true` si la sortie standard appartient au protocole MCP.
#[must_use]
pub fn stdout_reserved() -> bool {
    STDOUT_RESERVED.load(Ordering::Relaxed)
}

/// Écrit une ligne du journal du serveur (à la place de `println!`).
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        if $crate::say::stdout_reserved() {
            eprintln!($($arg)*);
        } else {
            println!($($arg)*);
        }
    };
}

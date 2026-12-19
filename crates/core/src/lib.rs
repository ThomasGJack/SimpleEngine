//! `se_core` — cœur de SimpleEngine : boucle à pas fixe, temps, scènes.
//!
//! Phase 0 : crate vide. Le contenu arrive en phase 2 (voir `ROADMAP.md`).

/// Nom du moteur, utilisé dans les logs et les titres de fenêtre.
pub const ENGINE_NAME: &str = "SimpleEngine";

/// Version du moteur (celle du workspace Cargo).
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_identity_is_set() {
        assert_eq!(ENGINE_NAME, "SimpleEngine");
        assert!(!ENGINE_VERSION.is_empty());
    }
}

//! Binaire de l'éditeur SimpleEngine.
//!
//! Phase 0 : affiche seulement le nom et la version du moteur.
//! L'interface egui arrive en phase 6 (voir `ROADMAP.md`).

fn main() {
    println!(
        "{} {} — éditeur",
        se_core::ENGINE_NAME,
        se_core::ENGINE_VERSION
    );
}

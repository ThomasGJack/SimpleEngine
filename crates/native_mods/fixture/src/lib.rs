//! Mod natif minimal (tests de `se_native_mods`) : expose l'ABI C attendue par le moteur.
// Exception à `unsafe` (docs/decisions.md, Greffe 5) : `no_mangle` est requis pour qu'un
// mod natif expose ses points d'entrée C.
#![allow(unsafe_code)]

/// Version de l'API native implémentée.
#[unsafe(no_mangle)]
pub extern "C" fn se_native_mod_api_version() -> u32 {
    1
}

/// Initialisation : 0 = succès.
#[unsafe(no_mangle)]
pub extern "C" fn se_native_mod_init() -> i32 {
    0
}

/// Fonction de démonstration appelée par le moteur.
#[unsafe(no_mangle)]
pub extern "C" fn se_native_mod_call(x: i64) -> i64 {
    x * 2 + 1
}

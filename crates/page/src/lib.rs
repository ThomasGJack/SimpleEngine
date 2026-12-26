//! Le jeu solo d'une page web (phase 214) : le client du PC, sans serveur ni installation.
//!
//! La page dépose l'archive du jeu en mémoire, puis appelle [`start`]. Voir `web/jeu.js`.

use std::path::Path;

use client::app::{PageEvent, run_page};
use wasm_bindgen::prelude::*;

#[allow(unsafe_code)]
unsafe extern "C" {
    fn __wasm_call_ctors();
}

/// Prépare le programme. À appeler une fois, avant [`start`], quand la page a branché ses
/// fichiers sur la mémoire du programme.
#[wasm_bindgen]
#[allow(unsafe_code)]
pub fn boot() {
    // SAFETY : la page appelle `boot` une seule fois, avant toute autre fonction. L'éditeur de
    // liens laisse au programme le soin de lancer les constructeurs de Luau (C++).
    unsafe { __wasm_call_ctors() }
    std::panic::set_hook(Box::new(|info| wasm_bindgen::throw_str(&info.to_string())));
}

/// Lance le jeu de l'archive `pak`. `tell(genre, texte)` reçoit « image » à la première image du
/// jeu et « fin » quand il s'arrête, avec l'erreur s'il y en a une.
///
/// # Errors
/// Archive illisible, projet invalide ou scène de départ impossible à charger.
#[wasm_bindgen]
pub fn start(pak: &str, tell: js_sys::Function) -> Result<(), JsError> {
    let tell = move |event| {
        let (kind, text) = match event {
            PageEvent::FirstImage => ("image", None),
            PageEvent::Stopped(error) => ("fin", error),
        };
        let _ = tell.call2(&JsValue::NULL, &kind.into(), &text.into());
    };
    run_page(Path::new(pak), tell).map_err(|e| JsError::new(&format!("{e:#}")))
}

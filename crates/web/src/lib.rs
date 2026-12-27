//! Toile (phase 38) : client navigateur de SimpleEngine.
//!
//! - [`session`] : la partie vue du navigateur (handshake, instantanés, entrées, prédiction),
//!   indépendante du transport, testée en natif contre un vrai serveur ;
//! - [`local`] : le même dessin pour un monde simulé dans la page, sans serveur (`se_demos`) ;
//! - `browser` (wasm32 seulement) : WebTransport ou WebSocket, rendu par `se_render`
//!   (sprites 2D, modèles 3D animés ; WebGPU, WebGL2 de secours pour la 2D), assets chargés
//!   par HTTP depuis `assets/` à côté de la page, clavier, boucle `requestAnimationFrame`.
//!
//! Construire la page : `sebuild --web` (ou le bouton « Build web » de l'éditeur, ou l'outil
//! MCP `build_game` avec `platform: "web"`) produit `index.html`, `se_web.js`,
//! `se_web_bg.wasm` et, avec un projet, une copie de ses `assets/`.

pub mod bench;
pub mod local;
pub mod retry;
pub mod screens;
pub mod session;

#[cfg(all(target_arch = "wasm32", feature = "online"))]
mod browser;
#[cfg(target_arch = "wasm32")]
pub mod canvas;
#[cfg(all(target_arch = "wasm32", feature = "online"))]
mod friends;
#[cfg(all(target_arch = "wasm32", feature = "online"))]
mod loading;
#[cfg(target_arch = "wasm32")]
pub mod sound;

/// Écrit dans la console du navigateur.
#[cfg(target_arch = "wasm32")]
pub fn log(text: &str) {
    web_sys::console::log_1(&wasm_bindgen::JsValue::from_str(text));
}

pub use session::{
    DrawAnimation, DrawEntity, Look, Note, SessionState, SessionStatus, SoundSource, ViewEntity,
    WebScene, WebSession,
};

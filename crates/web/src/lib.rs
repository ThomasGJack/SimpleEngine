//! Toile (phase 38) : client navigateur de SimpleEngine.
//!
//! - [`session`] : la partie vue du navigateur (handshake, instantanés, entrées, prédiction),
//!   indépendante du transport, testée en natif contre un vrai serveur ;
//! - `browser` (wasm32 seulement) : WebTransport ou WebSocket, rendu par `se_render`
//!   (sprites 2D, modèles 3D animés ; WebGPU, WebGL2 de secours pour la 2D), assets chargés
//!   par HTTP depuis `assets/` à côté de la page, clavier, boucle `requestAnimationFrame`.
//!
//! Construire la page : `sebuild --web` (ou le bouton « Build web » de l'éditeur, ou l'outil
//! MCP `build_game` avec `platform: "web"`) produit `index.html`, `se_web.js`,
//! `se_web_bg.wasm` et, avec un projet, une copie de ses `assets/`.

pub mod bench;
pub mod retry;
pub mod screens;
pub mod session;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
mod canvas;
#[cfg(target_arch = "wasm32")]
mod sound;

pub use session::{
    DrawAnimation, DrawEntity, Look, Note, SessionState, SessionStatus, SoundSource, ViewEntity,
    WebScene, WebSession,
};

//! Toile (phase 38) : client navigateur de SimpleEngine.
//!
//! - [`session`] : la partie vue du navigateur (handshake, instantanés, entrées, prédiction),
//!   indépendante du transport, testée en natif contre un vrai serveur ;
//! - `browser` (wasm32 seulement) : WebTransport ou WebSocket, rendu WebGPU (`wgpu`),
//!   clavier, boucle `requestAnimationFrame`.
//!
//! Construire la page : `sebuild web` (ou le bouton « Build web » de l'éditeur, ou l'outil
//! MCP `build_web`) produit `index.html`, `se_web.js` et `se_web_bg.wasm`.

pub mod session;

#[cfg(target_arch = "wasm32")]
mod browser;

pub use session::{SessionState, SessionStatus, ViewEntity, WebSession};

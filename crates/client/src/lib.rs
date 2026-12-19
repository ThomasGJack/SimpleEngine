//! `client` — runtime du jeu SimpleEngine (bibliothèque partagée par le binaire et ses tests).
//!
//! Phase 2 : charge une scène `.sescene`, fait tourner la logique à pas fixe et affiche les
//! sprites avec interpolation, ou tourne sans fenêtre (`--headless`).
//! Phase 5 : serveur MCP (`--mcp`) pour piloter le moteur depuis une IA.
//! Le réseau (renet2, prédiction) arrivera en phase 8.
//! Phase 17 : scènes 3D (`Model3d`, `Camera3d`, `DirectionalLight`), à l'écran et en capture.

pub mod capture;
pub mod demo;
pub mod keys;
pub mod mcp_runtime;
pub mod view;
pub mod view3d;

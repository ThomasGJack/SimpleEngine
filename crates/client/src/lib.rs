//! `client` — runtime du jeu SimpleEngine (bibliothèque partagée par le binaire et ses tests).
//!
//! Phase 2 : charge une scène `.sescene`, fait tourner la logique à pas fixe et affiche les
//! sprites avec interpolation, ou tourne sans fenêtre (`--headless`).
//! Phase 5 : serveur MCP (`--mcp`) pour piloter le moteur depuis une IA.
//! Phase 8 : mode multijoueur (`--connect IP:PORT`, module [`net_game`]).

pub mod capture;
pub mod demo;
pub mod mcp_runtime;
pub mod net_game;
pub mod view;

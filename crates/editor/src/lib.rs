//! `editor` — éditeur de SimpleEngine (egui + egui_dock), thème « Forge Doux ».
//!
//! Phase 6 : panneaux Viewport (Play/Pause/Step/Stop), Console, Journal IA, Hiérarchie,
//! Inspecteur, Assets ; Paramètres > IA (serveur MCP, port, jetons, permissions,
//! « Copier la config »). L'éditeur, l'IA (MCP) et les scripts partagent le même
//! historique de commandes.

pub mod actions;
pub mod asset_watch;
pub mod collab;
pub mod game_view;
pub mod gfx;
pub mod mcp_tools;
pub mod multiplayer;
pub mod orbit;
pub mod palette;
pub mod panels;
pub mod project;
pub mod reader;
pub mod scenes;
pub mod state;
pub mod theme;
pub mod tutorial;
pub mod viewport;

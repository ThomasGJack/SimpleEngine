//! `editor` — éditeur de SimpleEngine (egui + egui_dock), thème « Forge Doux ».
//!
//! Phase 6 : panneaux Viewport (Play/Pause/Step/Stop), Console, Journal IA, Hiérarchie,
//! Inspecteur, Assets ; Paramètres > IA (serveur MCP, port, jetons, permissions,
//! « Copier la config »). L'éditeur, l'IA (MCP) et les scripts partagent le même
//! historique de commandes.

pub mod actions;
pub mod asset_watch;
pub mod collab;
pub mod folders;
pub mod fx;
pub mod game_mouse;
pub mod game_view;
pub mod gfx;
pub mod guides;
pub mod headless;
pub mod icons;
pub mod invites;
pub mod journey;
pub mod live_edits;
pub mod mcp_tools;
pub mod moving;
pub mod multiplayer;
pub mod names;
pub mod orbit;
pub mod outline;
pub mod palette;
pub mod panels;
pub mod placing;
pub mod play_place;
pub mod prefabs;
pub mod prefs;
pub mod project;
pub mod quality;
pub mod reader;
pub mod reports;
pub mod scenes;
pub mod selection;
pub mod shot;
pub mod state;
pub mod team;
pub mod team_bugs;
pub mod team_files;
pub mod team_live;
pub mod team_trials;
pub mod tester;
pub mod theme;
pub mod thumbs;
pub mod tutorial;
pub mod viewport;

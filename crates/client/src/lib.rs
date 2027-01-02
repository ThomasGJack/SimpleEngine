//! `client` — runtime du jeu SimpleEngine (bibliothèque partagée par le binaire et ses tests).
//!
//! Phase 2 : charge une scène `.sescene`, fait tourner la logique à pas fixe et affiche les
//! sprites avec interpolation, ou tourne sans fenêtre (`--headless`).
//! Phase 5 : serveur MCP (`--mcp`) pour piloter le moteur depuis une IA.
//! Phase 7 : démo Pong (`pong`) avec menu traduit, manette, audio par bus et UI en jeu.
//! Phase 17 : scènes 3D (`Model3d`, `Camera3d`, `DirectionalLight`), à l'écran et en capture.
//! Phase 8 : mode multijoueur (`--connect IP:PORT`, module [`net_game`]).
//! Phase 13 : écran de mise à jour du cœur ([`update_screen`]).
//! Phase 39 : panneau d'admin en jeu et messages du serveur ([`admin_panel`]).
//! Phase 11 : ressources (`--resources`) et console (`restart <ressource>`).
//! Phase 33 : foules ([`crowd_view`] : animation sur GPU, LOD, imposteurs, amis).
//! Phase 36 : chat (journal, bulles, saisie) et voix mixée ([`chat_overlay`]), micro du joueur
//! ([`voice_talk`]).
//! Phase 84 : jeu dans un casque VR ([`vr`] : OpenXR, casque simulé).
//! Phase 16 : jeu distribué (`data.sepak` à côté de l'exécutable), services Steam.

pub use winit;

pub mod accessibility;
pub mod admin_panel;
pub mod app;
mod arrivals;
pub mod auto_tune;
pub mod blackbox;
pub mod capture;
pub mod character_view;
pub mod chat_overlay;
pub mod city_view;
pub mod clipboard;
pub mod cloth_view;
pub mod clothes_view;
pub mod collision_view;
pub mod console;
pub mod creator;
pub mod crowd_view;
pub mod damage_view;
pub mod demo;
pub mod detail_budget;
mod drops_view;
pub mod effects3d;
mod electric_view;
pub mod face_film;
pub mod face_view;
mod fire_detail;
pub mod fire_trial;
pub mod flag_view;
pub mod flesh_view;
pub mod flock_view;
mod flow_view;
pub mod machine_view;
pub mod people_view;
pub mod portrait;
mod rope_view;
mod spray_view;
// Le tableau de fidélité (phase 192) reste hors des jeux distribués.
#[cfg(feature = "mcp")]
pub mod fidelity;
pub mod fps_view;
pub mod frame_blend;
mod frame_gap;
pub mod friends;
pub mod game;
pub mod game_io;
pub mod game_ui;
pub mod gpu_recovery;
pub mod grain_view;
mod ground_view;
pub mod hud;
pub mod key_labels;
pub mod keys;
pub mod lamp_view;
pub mod light_meter;
mod liquid_view;
pub mod loose_view;
#[cfg(feature = "mcp")]
pub mod mcp_runtime;
mod part_labels;
mod photo_camera;
pub mod plants_view;
pub mod rubble_view;
pub mod soil_bench_view;
pub mod soil_live;
mod study_view;
// Build de distribution (sans MCP) : même interface, mais le type ne peut pas être construit.
mod loading;
pub mod loading_preview;
#[cfg(not(feature = "mcp"))]
#[path = "mcp_runtime_off.rs"]
pub mod mcp_runtime;
pub mod menu_memory;
pub mod mod_browser;
mod model_cache;
mod model_dates;
mod model_notes;
mod mods_fetch;
pub mod name_tags;
pub mod net_camera;
pub mod net_game;
pub mod net_graph;
pub mod net_input;
pub mod net_pad;
pub mod online_menu;
mod outfit_view;
pub mod pacing;
pub mod patine_view;
pub mod phone_keyboard;
pub mod pick;
pub mod play_screens;
pub mod player_data;
pub mod player_hud;
pub mod player_options;
pub mod pong;
mod preload;
pub mod race_net;
pub mod race_view;
mod rain_sound;
mod rain_view;
pub mod reader;
pub mod render_thread;
pub mod shader_cache;
mod smoke_fire;
pub mod sort_view;
pub mod space_view;
pub mod split_view;
pub mod text_entry;
pub mod touch_view;
mod tree_view;
mod tyre_view;
pub mod update_screen;
pub mod view;
pub mod view2d;
pub mod view3d;
pub mod view3d_texture;
pub mod view_quality;
pub mod voice_talk;
pub mod vr;
mod wardrobe;
mod warmup;
pub mod wear_view;
mod wheel_view;
pub mod wind_sound;
pub mod window_rest;
pub mod world_map;
pub mod world_panels;

//! `se_mcp` — serveur MCP de SimpleEngine : une IA pilote le moteur par des outils.
//!
//! Phase 5. Architecture :
//!
//! - [`McpServer`] tourne dans un fil à part (runtime `tokio`), en HTTP « Streamable »
//!   sur `127.0.0.1` uniquement (jeton obligatoire), ou en stdio.
//! - Chaque appel d'outil devient une [`McpRequest`] envoyée au fil du moteur, qui la
//!   traite avec [`handle_request`] entre deux images : le monde n'est jamais partagé
//!   entre fils.
//! - Les outils qui modifient le monde passent par `se_command` (annulables, journalisés
//!   avec la source `Mcp { client, tool }`). Chaque appel est aussi noté dans [`McpLog`].

mod access;
mod action;
mod anim;
mod arguments;
mod asset_links;
mod assetpipe;
mod audio;
mod audio_space;
mod auto_tune;
mod blackbox;
mod body;
mod bounds;
mod brain;
mod brain_live;
mod brain_train;
mod bridge;
mod build;
mod building;
mod cabin;
mod catalog;
mod character;
mod cine;
mod clothes;
mod code;
mod community;
mod components;
mod config;
mod creator;
mod creatures;
mod crowd;
mod debug;
mod debugger;
mod deploy;
mod destruction;
mod detail;
mod dispatch;
mod editing;
mod electric;
mod engine_block;
mod engine_sound;
mod environment;
mod evacuation;
mod face;
mod fidelity;
mod figure;
mod fingers;
mod fire;
mod flesh;
mod flow_tools;
mod gait;
mod game_data;
mod gamegen;
mod gameplay;
mod gas;
mod generation;
mod gestures;
mod hands;
mod heat;
mod heavens;
mod hints;
mod horn;
mod inputs;
mod joints;
mod journal;
mod lab;
mod light_bake;
mod light_meter;
mod lights;
pub mod link;
mod liquid;
mod living_sky;
mod loading;
mod locale;
mod loose_ground;
mod machines;
mod materials;
mod matter;
mod mechanisms;
mod mirror;
mod mixer;
mod mobile;
mod mod_tools;
mod model_info;
mod model_relief;
mod mods;
mod nav;
mod nav_levels;
mod naval;
mod pantin;
mod patine;
mod photo;
mod photo_object;
mod physics;
mod pixel;
mod platform;
mod play;
mod populate;
mod prefab;
mod proc;
mod publish;
mod quality;
mod race;
mod rain;
mod reach;
mod reliability;
mod render;
mod replaced;
mod river;
mod rock;
mod ropes;
mod script_events;
mod senses;
mod server;
mod sound_reference;
mod space;
mod structure;
mod talk;
mod tech;
mod terrain;
mod tools;
mod trail;
mod tree;
mod twod;
mod tyre_bench;
mod tyres;
mod ui;
mod ui_world;
mod upgrade;
mod vehicle;
mod vehicle_compare;
mod vehicle_damage;
mod wear;
mod wind;
mod wording;
mod workshop;
mod world;

pub use asset_links::plan_command;
pub use bounds::{check_bounds, unknown_args};
pub use bridge::{McpRequest, ToolContent, ToolReply};
pub use build::{
    BuildJobs, BuildRuntime, BuiltGame, build_running, last_build, last_build_output,
    start_android_build, start_build, start_web_build,
};
pub use building::show_buildings;
pub use catalog::{AppTools, DOMAINS, Domain, all_tools, domain_coverage, tool_group};
pub use components::{ENGINE_COMPONENTS, USUAL_DENSITY, starting_value};
pub use config::{
    ClientEntry, DEFAULT_PORT, McpConfig, McpConfigError, Permission, generate_token,
};
pub use creator::{CreatorStudio, creator_api, creator_local, prepare_saves};
pub use debug::{GoldenShot, golden_shots};
pub use deploy::{DEFAULT_SAVE_DIR, DeployJobs, deploy_status, start_deploy};
pub use dispatch::{RunState, ScreenshotFn, ScreenshotRequest, ToolContext, handle_request};
pub use hints::ToolHints;
pub use journal::{McpLog, McpLogEntry};
pub use light_bake::{LIGHT_MEGABYTES, light_command, light_file};
pub use loading::game_name;
pub use photo_object::{
    PhotoJobs, PhotoModels, PhotoState, fetch_photo_models, finish_photo_object, photo_object_ready,
};
pub use play::{MAX_PLAY_TICKS, MAX_VIDEO_FRAMES};
pub use populate::{DEFAULT_KIT_PATH, install_populate};
pub use publish::{IMAGE_FILE, PublishDesk, export_page, page_dir, publish_desk};
pub use reach::{TEXT_LIMIT, problems, signature};
pub use se_render::builtin_shape;
pub use server::{McpServer, TOKEN_PLACEHOLDER, client_config_hint, client_config_snippet};
pub use tech::{TECH_GUIDES, TechCost, TechGuide, TechStep, guides_for};
pub use terrain::TerrainCache;
pub use tools::{ToolDef, tool_defs};
pub use upgrade::upgrade_command;
pub use wording::understand;

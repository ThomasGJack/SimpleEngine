//! `se_build` — build de distribution SimpleEngine (phase 16).
//!
//! - [`project`] : fichier projet `.seproj` (nom, version, scène de départ, Steam).
//! - [`pak`] : archive `.sepak` (écriture déterministe, montage dans un cache au lancement).
//! - [`dist`] : dossier prêt à envoyer sur Steam (runtime release sans éditeur ni MCP,
//!   `.sepak`, scripts `steamcmd`).
//!
//! - [`licences`] : `LICENCES.txt`, la mention du moteur et des autres auteurs à côté de chaque jeu.
//! - [`upgrade`] (phase 157) : mise à jour d'un projet, avec aperçu et retour arrière.
//! - [`private_paths`] : aucun chemin personnel dans les exécutables distribués.
//! - [`android`] (phase 147) : `<Jeu>.apk` pour téléphones et tablettes.
//! - [`mobile`] (phase 134) : paquet d'assets pour téléphone, textures ASTC ou ETC2.
//! - [`platforms`] (phase 61) : Windows, Linux, macOS (`.app`), Steam Deck.
//!
//! Le binaire `sebuild` expose [`dist::build`] en ligne de commande ; le bouton « Build » de
//! l'éditeur appellera la même fonction.

pub mod android;
pub mod dist;
mod error;
pub mod licences;
pub mod mobile;
pub mod mods;
mod multiplayer;
pub mod pak;
pub mod platforms;
pub mod private_paths;
pub mod project;
pub mod resources;
pub mod upgrade;
pub mod web;

pub use dist::{
    BuildOptions, BuildReport, DIST_PAK_NAME, build, bundled_runtime, default_workspace,
    installed_root, pack_for_page,
};
pub use error::BuildError;
pub use licences::{LICENCES_FILE, Program, REQUIRED_NOTICE, licences_text, third_party_text};
pub use mobile::{MobileBuildOptions, MobileBuildReport, build_mobile};
pub use mods::{
    MODKIT_DIR, MODKIT_FILE, MODKIT_VERSION, ModKitManifest, ModKitReport, ModdableKind,
    ModsSettings, engine_version, export_modkit, matches_any, matches_pattern,
};
pub use multiplayer::SERVER_DIR;
pub use pak::{
    MountedPak, PakCompression, PakReport, mount_pak, mounted_pak, write_pak, write_pak_with,
};
pub use platforms::DistPlatform;
pub use private_paths::PrivatePaths;
pub use project::{
    MobileOrientation, MobileSettings, MultiplayerSettings, PROJECT_EXTENSION, PROJECT_VERSION,
    PipelineSettings, ProjectFile, SteamSettings,
};
pub use resources::{RESOURCES_DIR, TALK_DIR, stage_resources};
pub use se_assetpipe::{PipelineReport, TextureMode, TextureTarget};
pub use web::{WebBuildOptions, WebBuildReport, build_web, copy_web_assets};

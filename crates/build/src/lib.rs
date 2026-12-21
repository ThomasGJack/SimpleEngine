//! `se_build` — build de distribution SimpleEngine (phase 16).
//!
//! - [`project`] : fichier projet `.seproj` (nom, version, scène de départ, Steam).
//! - [`pak`] : archive `.sepak` (écriture déterministe, montage dans un cache au lancement).
//! - [`dist`] : dossier prêt à envoyer sur Steam (runtime release sans éditeur ni MCP,
//!   `.sepak`, scripts `steamcmd`).
//!
//! - [`platforms`] (phase 61) : Windows, Linux, macOS (`.app`), Steam Deck.
//!
//! Le binaire `sebuild` expose [`dist::build`] en ligne de commande ; le bouton « Build » de
//! l'éditeur appellera la même fonction.

pub mod dist;
mod error;
pub mod pak;
pub mod platforms;
pub mod project;
pub mod resources;

pub use dist::{BuildOptions, BuildReport, DIST_PAK_NAME, build, default_workspace};
pub use error::BuildError;
pub use pak::{MountedPak, PakCompression, PakReport, mount_pak, write_pak, write_pak_with};
pub use platforms::DistPlatform;
pub use project::{
    PROJECT_EXTENSION, PROJECT_VERSION, PipelineSettings, ProjectFile, SteamSettings,
};
pub use resources::{RESOURCES_DIR, TALK_DIR, stage_resources};
pub use se_assetpipe::{PipelineReport, TextureMode};

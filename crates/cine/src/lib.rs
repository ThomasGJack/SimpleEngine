//! `se_cine` — cinématiques, mode photo, replays et export vidéo (phase 59).
//!
//! - [`Cinematic`] : fichier `.secine` (JSON versionné), pistes de clés sur n'importe quel
//!   champ numérique d'un composant (`Transform3d.translation`, `Camera3d.target`,
//!   `Sprite.color`…), caméra de capture (2D ou 3D) et événements texte. L'évaluation est
//!   déterministe et produit des [`se_command::Command`] : l'état reste dans l'ECS.
//! - [`PhotoFilters`] : mode photo, filtres CPU sur une image RGBA.
//! - [`Replay`] / [`ReplayRecorder`] : enregistrement par tick (`.sereplay`), relecture.
//! - [`AviWriter`] : vidéo AVI MJPEG écrite sans dépendance externe ; [`export_frames`]
//!   rend une cinématique image par image.

mod avi;
mod error;
mod photo;
mod replay;
mod timeline;
mod video;

pub use avi::{AviInfo, AviWriter, encode_jpeg, inspect_avi};
pub use error::CineError;
pub use photo::PhotoFilters;
pub use replay::{
    REPLAY_EXTENSION, REPLAY_VERSION, Replay, ReplayFrame, ReplayRecorder, WorldState,
    install_replay_system, record_replay_system, state_commands,
};
pub use timeline::{
    CAMERA_FIELDS, CINE_EXTENSION, CINE_VERSION, CameraPose, CineEvent, Cinematic, Ease, Key,
    Target, Track, apply_at, restore,
};
pub use video::{RenderFn, VideoOptions, export_frames, find_ffmpeg, transcode_mp4};

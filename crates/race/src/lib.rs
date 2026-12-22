//! Jeux de voiture (phase 171) : circuit, décor, voitures, adversaires, règles, caméra et
//! compteur, construits à partir de quelques phrases.
//!
//! - [`RaceGame`] et [`TrackPoint`] : tout le jeu, dans la scène, modifiable à la main ;
//! - [`Track`], [`RaceGround`] : la route et le sol de la physique, calculés d'après ces points.

pub mod brief;
pub mod camera;
pub mod cars;
pub mod driver;
mod error;

pub mod garage;
pub mod ground;
pub mod hud;
pub mod layout;
pub mod mesh;
pub mod net;
pub mod project;
pub mod props;
pub mod rides;
pub mod scene;
pub mod settings;
pub mod sim;
pub mod solid;
pub mod sounds;
pub mod state;
pub mod systems;
pub mod track;
pub mod ui;

pub use error::RaceError;
pub use settings::{
    CarSpec, CarStyle, Difficulty, Handling, Landscape, MAX_CARS, MAX_POINTS, RaceGame, RaceMode,
    Suspension, TrackPoint, default_cars,
};
pub use state::{
    CameraView, Phase, PieceKind, RaceCamera, RaceCar, RaceHud, RacePiece, RaceProgress, RaceState,
};
pub use systems::{RaceServer, install, race_report, return_to_menu, start_race};
pub use track::{Node, Projection, Sample, Track};

/// Nom de l'entité qui porte [`RaceGame`] : l'affichage en jeu y lit ses valeurs.
pub const HUD_NAME: &str = "Course";

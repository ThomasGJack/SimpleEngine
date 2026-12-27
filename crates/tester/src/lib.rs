//! Testeur de jeux (phase 217) : un bouton, et des joueurs automatiques jouent au jeu, cherchent
//! ses défauts et les prouvent.
//!
//! Tout se passe sur cet ordinateur, sans fenêtre et plus vite que le temps réel. Les joueurs ont
//! les touches et les règles d'une personne : chaque partie part du départ et n'avance que par des
//! gestes ([`press`]). Pour revenir à un endroit, ils refont leurs gestes ([`notes`]).
//!
//! 1. [`bearings`] : quel objet se dirige, et avec quels boutons ;
//! 2. [`explore`] : cinq caractères ([`player`]) jouent côte à côte, [`watch`] surveille ;
//! 3. [`review`] : ce qui ne se voit qu'en comparant les parties ;
//! 4. [`proof`] : chaque soupçon est rejoué dans une partie neuve, sinon il est écarté ;
//! 5. [`report`] et [`map`] : le rapport, la carte, les corrections proposées ([`fix`]).
//!
//! Le testeur ne modifie jamais le jeu, et ne juge pas s'il est amusant.

pub mod bearings;
pub mod defect;
pub mod desk;
pub mod error;
pub mod explore;
pub mod fix;
pub mod game;
pub mod map;
pub mod notes;
pub mod player;
pub mod press;
pub mod progress;
pub mod proof;
pub mod report;
pub mod review;
pub mod run;
pub mod scenery;
pub mod watch;

pub use defect::{Kind, Severity};
pub use desk::{Desk, Progress, no_report};
pub use error::TesterError;
pub use game::{Painter, Workshop};
pub use player::Player;
pub use report::{Defect, Edit, Fix, HUMAN_NOTE, MAP_FILE, Report, State};
pub use run::{Options, Outside, Status, check, test};

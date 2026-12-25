//! `se_fidelity` — tableau de fidélité (phase 192) : le moteur comparé à toutes ses références,
//! avec l'écart et le coût sur la même ligne.
//!
//! - Une **référence** est une ligne d'un fichier texte `.seref` ([`Subject`], [`Line`]) :
//!   valeur, unité, source, tolérance, et ce qui la mesure.
//! - Une **sonde** ([`Probe`]) fait tourner un banc du moteur et rend des mesures. Une scène
//!   jouée telle quelle se mesure sans code : voir [`Scene`].
//! - [`Board::run`] mesure et juge ; [`History`] garde les écarts d'une version à l'autre et
//!   signale celui qui grandit ; [`page`] écrit la page de la documentation.
//!
//! Le tableau mesure, il ne règle rien.

mod board;
mod defect;
mod desk;
mod error;
mod file;
mod history;
mod page;
mod probe;
pub mod probes;

pub use board::{Board, Mode, Options, Report, Row, Status, SubjectReport, Verdict};
pub use defect::Defect;
pub use desk::{Checked, Desk, PERF_FOLDER, Progress, Setup, check, history_file, system};
pub use error::FidelityError;
pub use file::{Line, Scene, Subject, Take, Tolerance};
pub use history::{Change, Entry, HISTORY_VERSION, History, WORSE};
pub use page::page;
pub use probe::{Ask, Cost, Curve, Picture, Probe, ProbeError, Reading};

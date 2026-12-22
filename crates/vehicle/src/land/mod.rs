//! Engins terrestres (phase 167) : ce qui ne se conduit pas comme une voiture.
//!
//! - [`bike`] : motos et vélos, en équilibre sur deux roues ;
//! - [`trailer`] : attelages articulés, du van à la semi-remorque ;
//! - [`train`] : rames sur rails, attelages et freins à air ;
//! - [`rail`] : voies ferrées, et [`lay`] pour les poser sur le terrain ;
//! - [`tracks`] : engins à chenilles ;
//! - [`arm`] : tourelle et bras hydrauliques des engins de chantier ;
//! - [`drive`] : touches du joueur, deux-roues et trains ;
//! - [`state`] : ce que ces engins gardent d'un pas à l'autre ;
//! - [`view`] : dessin des voies et mise à jour de tout ce qui se déduit de l'état ;
//! - [`units`] : remorques, wagons et segments de bras affichés avec le véhicule.
//!
//! Chaque module est une fonction pure de son état, sans hasard : le serveur et le
//! conducteur calculent la même chose. Les lois citées servent aussi aux tests.

pub mod arm;
pub mod bike;
pub mod dig;
pub mod drive;
pub mod lay;
pub mod rail;
pub mod state;
pub mod tracks;
pub mod trailer;
pub mod train;
pub mod units;
pub mod view;

use glam::Vec3;

pub use state::{LandState, Rigging};
pub use units::{Unit, UnitKind, VehicleUnit};
pub use view::{ShownLand, refresh, refresh_rails};

/// Ce qu'un plan contient de propre aux engins terrestres.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Land {
    /// Moto ou vélo.
    pub bike: Option<bike::BikeParams>,
    /// Milieu des roues au sol d'un deux-roues (m, repère du véhicule).
    pub foot: Vec3,
    /// Vitesse bridée (m/s), 0 = libre.
    pub limit: f32,
    /// Train.
    pub train: Option<train::Train>,
    /// Bras hydraulique.
    pub arm: Option<arm::Arm>,
    /// Remorques, dans l'ordre.
    pub trailers: Vec<trailer::Trailer>,
    /// Attelage arrière du véhicule.
    pub hook: Vec3,
    /// Pièces affichées à part : remorques, wagons, tourelle, segments.
    pub units: Vec<Unit>,
}

//! Engins terrestres (phase 167) : ce qui ne se conduit pas comme une voiture.
//!
//! - [`bike`] : motos et vélos, en équilibre sur deux roues ;
//! - [`trailer`] : attelages articulés, du van à la remorque de camion ;
//! - [`train`] : rames sur rails, attelages et freins à air ;
//! - [`rail`] : voies ferrées ;
//! - [`tracks`] : engins à chenilles ;
//! - [`arm`] : bras hydrauliques des engins de chantier.
//!
//! Chaque module est une fonction pure de son état, sans hasard : le serveur et le
//! conducteur calculent la même chose. Les lois citées servent aussi aux tests.

pub mod arm;
pub mod bike;
pub mod rail;
pub mod tracks;
pub mod trailer;
pub mod train;

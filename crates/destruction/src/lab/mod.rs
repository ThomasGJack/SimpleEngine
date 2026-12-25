//! Laboratoire : les essais classiques (traction, compression, flexion, choc) rejoués par le
//! calcul, avec la courbe entière, et comparés à ce qui est publié (phase 204).

pub mod bench;
pub mod dice;
pub mod fatigue;
pub mod fibre;
pub mod section;
pub mod trial;

pub use bench::{Expected, Matter, Report, TestRequest, run};
pub use trial::{Beam, Curve, Point, Specimen, Struck, Trial};

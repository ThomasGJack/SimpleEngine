//! Laboratoire : les essais classiques (traction, compression, flexion, choc) rejoués par le
//! calcul, avec la courbe entière, et comparés à ce qui est publié (phase 204).

pub mod bench;
mod cohesive;
pub mod dice;
pub mod fatigue;
pub mod fibre;
pub mod machine;
pub mod published;
pub mod section;
pub mod trial;

pub use bench::{Expected, Matter, Report, TestRequest, run};
pub use machine::{
    BenchRequest, Layout, TestBench, bench_command, bench_step, moment, parts_at, point_at,
};
pub use trial::{Beam, Curve, Point, Specimen, Struck, Trial};

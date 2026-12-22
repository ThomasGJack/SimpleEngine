//! SimpleEngine : nombres du solveur de contacts.
//!
//! En double précision (`f64`), seules les positions ont besoin de tous leurs chiffres : loin du
//! centre du monde, un `f32` les arrondit au centimètre. Les efforts, les vitesses et les bras de
//! levier d'un contact restent petits où qu'il soit. Le solveur les calcule donc en `f32`, quatre
//! contacts par instruction, dans un repère posé sur l'un des deux corps. En simple précision,
//! rien ne change.

#[cfg(feature = "dim3")]
use crate::math::{Real, SIMD_WIDTH, Vector};
#[cfg(all(feature = "dim2", feature = "f32"))]
use crate::math::Real;

/// Quatre nombres du solveur de contacts.
#[cfg(feature = "f64")]
pub type SolverSimd = simba::simd::WideF32x4;
/// Un nombre du solveur de contacts.
#[cfg(feature = "f64")]
pub type SolverReal = f32;
/// Quatre nombres du solveur de contacts.
#[cfg(feature = "f32")]
pub type SolverSimd = crate::math::SimdReal;
/// Un nombre du solveur de contacts.
#[cfg(feature = "f32")]
pub type SolverReal = Real;

/// Rassemble un nombre par contact.
#[cfg(feature = "dim3")]
#[inline(always)]
pub(crate) fn solver_lanes(mut value: impl FnMut(usize) -> Real) -> SolverSimd {
    let lanes: [SolverReal; SIMD_WIDTH] = core::array::from_fn(|ii| value(ii) as SolverReal);
    SolverSimd::from(lanes)
}

/// Rassemble un vecteur par contact.
#[cfg(feature = "dim3")]
#[inline(always)]
pub(crate) fn solver_vectors(value: impl FnMut(usize) -> Vector) -> na::Vector3<SolverSimd> {
    let v: [Vector; SIMD_WIDTH] = core::array::from_fn(value);
    na::Vector3::new(
        solver_lanes(|ii| v[ii].x),
        solver_lanes(|ii| v[ii].y),
        solver_lanes(|ii| v[ii].z),
    )
}

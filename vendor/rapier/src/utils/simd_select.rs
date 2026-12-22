//! SimdSelect trait for conditional selection.

use crate::math::SimdReal;
use crate::math::{Real, Vector};
#[cfg(all(feature = "dim3", feature = "f64"))]
use crate::utils::SolverSimd;
use simba::simd::SimdValue;

/// Trait for conditional selection between two values.
pub trait SimdSelect<N: SimdValue> {
    /// Select between `self` and `if_false` based on `condition`.
    fn select(self, condition: N::SimdBool, if_false: Self) -> Self;
}

impl SimdSelect<Real> for Vector {
    #[inline]
    fn select(self, condition: bool, if_false: Self) -> Self {
        if condition { self } else { if_false }
    }
}

#[cfg(not(target_arch = "spirv"))]
impl SimdSelect<SimdReal> for na::Vector3<SimdReal> {
    #[inline]
    fn select(self, condition: <SimdReal as SimdValue>::SimdBool, if_false: Self) -> Self {
        SimdValue::select(self, condition, if_false)
    }
}

// SimpleEngine : voir `utils::solver_simd`.
#[cfg(all(feature = "dim3", feature = "f64"))]
impl SimdSelect<SolverSimd> for na::Vector3<SolverSimd> {
    #[inline]
    fn select(self, condition: <SolverSimd as SimdValue>::SimdBool, if_false: Self) -> Self {
        SimdValue::select(self, condition, if_false)
    }
}

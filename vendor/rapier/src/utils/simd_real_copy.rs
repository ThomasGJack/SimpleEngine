//! SimdRealCopy trait for real numbers used by Rapier.

use simba::simd::SimdRealField;

/// The trait for real numbers used by Rapier.
///
/// This includes `f32`, `f64` and their related SIMD types.
pub trait SimdRealCopy: SimdRealField + Copy {}
impl<T: SimdRealField + Copy> SimdRealCopy for T {}

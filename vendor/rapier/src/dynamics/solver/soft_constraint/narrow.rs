//! SimpleEngine: velocity changes in single precision, four numbers per particle, for the loops
//! that read or write a whole soft body for one contact. The velocities themselves stay in full
//! precision: only what a pass adds to them goes through here.

use crate::math::{DIM, Real, Vector};

/// A vector on four lanes (the last ones are zero), so that whole registers are read and written.
pub(crate) type Narrow = [f32; 4];

#[inline(always)]
#[cfg_attr(not(feature = "fem"), allow(dead_code))]
#[allow(clippy::unnecessary_cast)]
pub(crate) fn narrow(v: Vector) -> Narrow {
    core::array::from_fn(|k| if k < DIM { v[k] as f32 } else { 0.0 })
}

#[inline(always)]
#[allow(clippy::unnecessary_cast)]
pub(crate) fn widen(v: Narrow) -> Vector {
    let mut out = Vector::ZERO;
    for k in 0..DIM {
        out[k] = v[k] as Real;
    }
    out
}

/// `out += u · weight`, on the widest vectors of the processor; one product and one sum per number
/// everywhere, so the result does not depend on the processor.
#[inline]
pub(crate) fn add_scaled(out: &mut [Narrow], u: &[Narrow], weight: f32) {
    #[inline(always)]
    fn run(out: &mut [Narrow], u: &[Narrow], weight: f32) {
        for (o, u) in out.as_flattened_mut().iter_mut().zip(u.as_flattened()) {
            *o += *u * weight;
        }
    }
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide(out: &mut [Narrow], u: &[Narrow], weight: f32) {
            run(out, u, weight);
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(out, u, weight) };
        }
    }
    run(out, u, weight);
}

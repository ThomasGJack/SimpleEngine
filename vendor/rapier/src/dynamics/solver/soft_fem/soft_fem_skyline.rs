//! The direct factorization of a FEM step matrix: a skyline (envelope) Cholesky under a reverse
//! Cuthill-McKee ordering of the particles. Cholesky fill-in stays inside the envelope of the
//! permuted matrix: factorization and solves cost its size, a few times a mesh matrix's non-zeros.

use crate::alloc_prelude::*;
use crate::math::{DIM, Real, Vector};
#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use simba::scalar::{ComplexField as _, RealField as _};

use super::soft_fem_sparse::BlockMatrix;

/// The skyline Cholesky factorization of a symmetric positive-definite block matrix, in the
/// ordering computed from its pattern (see the module docs). The ordering and the envelope are
/// built once per pattern; [`Self::factorize`] refills and refactorizes for the current values.
#[derive(Clone, Debug)]
pub(crate) struct SkylineCholesky {
    /// Permuted block index to particle.
    perm: Vec<u32>,
    /// Particle to permuted block index.
    inv_perm: Vec<u32>,
    /// Per permuted degree of freedom, the first column of its envelope row.
    first: Vec<u32>,
    /// Start of every row's envelope in `values` (row `i` holds the columns `first[i]..=i`).
    row_start: Vec<usize>,
    /// The factor `L` (lower triangle, row by row over the envelope).
    values: Vec<Real>,
    /// SimpleEngine: the same factor in single precision, empty when it would not be accurate.
    narrow: Vec<f32>,
    /// The permuted right-hand side, then solution, of a solve.
    scratch: Vec<Real>,
    narrow_scratch: Vec<f32>,
    /// SimpleEngine: the systems solved side by side.
    lanes: Vec<[f32; LANES]>,
}

impl SkylineCholesky {
    /// The ordering and envelope of `pattern` (its values are ignored).
    pub fn new(pattern: &BlockMatrix) -> Self {
        let n = pattern.num_rows();
        // The particle adjacency, without the diagonal.
        let mut offsets = Vec::with_capacity(n + 1);
        let mut adjacency: Vec<u32> = Vec::new();
        offsets.push(0u32);
        for r in 0..n {
            pattern.for_each_block_of_row(r as u32, |c, _| {
                if c as usize != r {
                    adjacency.push(c);
                }
            });
            offsets.push(adjacency.len() as u32);
        }
        let neighbors = |v: usize| &adjacency[offsets[v] as usize..offsets[v + 1] as usize];
        let perm = reverse_cuthill_mckee(n, neighbors);
        let mut inv_perm = vec![0u32; n];
        for (i, &p) in perm.iter().enumerate() {
            inv_perm[p as usize] = i as u32;
        }
        // The envelope: a block row starts at its lowest permuted neighbor.
        let mut first = Vec::with_capacity(n * DIM);
        let mut row_start = Vec::with_capacity(n * DIM + 1);
        row_start.push(0usize);
        for (i, &p) in perm.iter().enumerate() {
            let mut first_block = i;
            for &c in neighbors(p as usize) {
                first_block = first_block.min(inv_perm[c as usize] as usize);
            }
            for d in 0..DIM {
                let row = i * DIM + d;
                let col = first_block * DIM;
                first.push(col as u32);
                row_start.push(row_start[row] + (row - col + 1));
            }
        }
        let envelope = row_start[n * DIM];
        Self {
            perm,
            inv_perm,
            first,
            row_start,
            values: vec![0.0; envelope],
            narrow: Vec::new(),
            scratch: vec![0.0; n * DIM],
            narrow_scratch: vec![0.0; n * DIM],
            lanes: Vec::new(),
        }
    }

    /// The number of stored factor entries.
    #[cfg(test)]
    pub fn envelope_len(&self) -> usize {
        self.values.len()
    }

    /// Factorizes `matrix` (same pattern as the one this was built from). Returns `false` when
    /// the matrix is not positive definite (the factor is then unusable).
    pub fn factorize(&mut self, matrix: &BlockMatrix) -> bool {
        let Self {
            inv_perm,
            first,
            row_start,
            values,
            narrow,
            lanes,
            ..
        } = self;
        let n_dofs = first.len();
        narrow.clear();
        values.fill(0.0);
        // The lower triangle of the permuted matrix into the envelope.
        for r in 0..matrix.num_rows() {
            let i = inv_perm[r] as usize;
            matrix.for_each_block_of_row(r as u32, |c, block| {
                let j = inv_perm[c as usize] as usize;
                if j > i {
                    return;
                }
                for d in 0..DIM {
                    let row = i * DIM + d;
                    let base = row_start[row] - first[row] as usize;
                    for e in 0..DIM {
                        let col = j * DIM + e;
                        if col <= row {
                            values[base + col] = block.col(e)[d];
                        }
                    }
                }
            });
        }
        // Single precision first; a matrix too stiff for it starts again in full precision.
        #[allow(clippy::unnecessary_cast)]
        narrow.extend(values.iter().map(|v| *v as f32));
        if factorize_lanes(first, row_start, narrow, lanes) {
            let (mut least, mut most) = (f32::MAX, 0.0f32);
            for i in 0..n_dofs {
                let pivot = narrow[row_start[i + 1] - 1];
                least = least.min(pivot);
                most = most.max(pivot);
            }
            if most * most <= NARROW_RATIO * least * least {
                return true;
            }
        }
        narrow.clear();
        factorize_rows(first, row_start, values)
    }

    /// SimpleEngine: the answers to a unit push on each axis of [`BATCH`] particles at once, handed
    /// to `answer(lane, particle, component, value)`, lane `DIM p + axis` for the `p`-th of
    /// `particles` (`u32::MAX`: none). `false` when the factor is not in single precision.
    pub fn solve_units(
        &mut self,
        particles: &[u32; BATCH],
        mut answer: impl FnMut(usize, usize, usize, f32),
    ) -> bool {
        if self.narrow.is_empty() {
            return false;
        }
        let n = self.first.len();
        self.lanes.clear();
        self.lanes.resize(n, [0.0; LANES]);
        let mut start = n;
        for (k, &p) in particles.iter().enumerate() {
            if p == u32::MAX {
                continue;
            }
            let row = self.inv_perm[p as usize] as usize * DIM;
            start = start.min(row);
            for d in 0..DIM {
                self.lanes[row + d][k * DIM + d] = 1.0;
            }
        }
        solve_lanes(&self.first, &self.row_start, &self.narrow, start, &mut self.lanes);
        for (rows, &p) in self.lanes.chunks_exact(DIM).zip(&self.perm) {
            for (d, row) in rows.iter().enumerate() {
                for (lane, value) in row.iter().enumerate() {
                    answer(lane, p as usize, d, *value);
                }
            }
        }
        true
    }

    /// Solves `A x = b` with the last factorization (`b` and `x` per particle).
    ///
    /// SimpleEngine: in single precision when the matrix is well enough conditioned for it: half
    /// the memory to read, twice the terms at a time.
    pub fn solve(&mut self, b: &[Vector], x: &mut [Vector]) {
        if self.narrow.is_empty() {
            gather(&self.perm, b, &mut self.scratch, |v| v);
            solve_rows(&self.first, &self.row_start, &self.values, &mut self.scratch);
            scatter(&self.perm, &self.scratch, x, |v| v);
        } else {
            gather(&self.perm, b, &mut self.narrow_scratch, |v| v as f32);
            solve_rows(&self.first, &self.row_start, &self.narrow, &mut self.narrow_scratch);
            scatter(&self.perm, &self.narrow_scratch, x, |v| v as Real);
        }
    }
}

/// SimpleEngine: largest ratio between the pivots of a matrix solved in single precision: past it
/// the rounding would show in the softest motions.
const NARROW_RATIO: f32 = 1.0e5;

/// SimpleEngine: particles answered at once by [`SkylineCholesky::solve_units`], and the systems
/// solved side by side for them.
pub(crate) const BATCH: usize = 8;
const LANES: usize = BATCH * DIM;

/// SimpleEngine: `out −= u · weight`, lane by lane.
#[inline(always)]
fn subtract_scaled(out: &mut [f32; LANES], u: &[f32; LANES], weight: f32) {
    let u = *u;
    let mut sum = *out;
    for (o, u) in sum.iter_mut().zip(&u) {
        *o -= *u * weight;
    }
    *out = sum;
}

/// SimpleEngine: Cholesky in place, [`LANES`] rows at a time side by side: they are solved
/// together against the rows above (a forward substitution), then among themselves. `false` when
/// the matrix is not positive definite.
#[allow(clippy::neg_cmp_op_on_partial_ord)] // A NaN pivot must fail the factorization.
fn factorize_lanes(
    first: &[u32],
    row_start: &[usize],
    values: &mut [f32],
    lanes: &mut Vec<[f32; LANES]>,
) -> bool {
    #[inline(always)]
    fn run(
        first: &[u32],
        row_start: &[usize],
        values: &mut [f32],
        lanes: &mut [[f32; LANES]],
    ) -> bool {
        let n = first.len();
        for start in (0..n).step_by(LANES) {
            let end = (start + LANES).min(n);
            let from = first[start..end].iter().min().map_or(start, |f| *f as usize);
            lanes[from..end].fill([0.0; LANES]);
            for (lane, r) in (start..end).enumerate() {
                let fr = first[r] as usize;
                for (x, v) in lanes[fr..=r].iter_mut().zip(&values[row_start[r]..]) {
                    x[lane] = *v;
                }
            }
            for j in from..start {
                let fj = first[j] as usize;
                let k0 = fj.max(from);
                let row = &values[row_start[j] + k0 - fj..row_start[j] + j - fj + 1];
                let Some((pivot, row)) = row.split_last() else { continue };
                let (above, rest) = lanes.split_at_mut(j);
                let mut sum = rest[0];
                for (l, y) in row.iter().zip(&above[k0..]) {
                    subtract_scaled(&mut sum, y, *l);
                }
                let inv = 1.0 / *pivot;
                for v in &mut sum {
                    *v *= inv;
                }
                rest[0] = sum;
            }
            let count = end - start;
            let (above, block) = lanes[from..end].split_at_mut(start - from);
            for x in above.iter() {
                for (d, w) in block.iter_mut().zip(x) {
                    subtract_scaled(d, x, *w);
                }
            }
            for c in 0..count {
                let pivot = block[c][c];
                if !(pivot > 0.0) {
                    return false;
                }
                let inv = 1.0 / f32::sqrt(pivot);
                for v in &mut block[c] {
                    *v *= inv;
                }
                let (done, rest) = block.split_at_mut(c + 1);
                let x = &done[c];
                for (d, o) in rest.iter_mut().zip(&x[c + 1..]) {
                    subtract_scaled(d, x, *o);
                }
            }
            for (lane, r) in (start..end).enumerate() {
                let fr = first[r] as usize;
                for (x, v) in lanes[fr..=r].iter().zip(&mut values[row_start[r]..]) {
                    *v = x[lane];
                }
            }
        }
        true
    }
    lanes.resize(first.len(), [0.0; LANES]);
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide(
            first: &[u32],
            row_start: &[usize],
            values: &mut [f32],
            lanes: &mut [[f32; LANES]],
        ) -> bool {
            run(first, row_start, values, lanes)
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(first, row_start, values, lanes) };
        }
    }
    run(first, row_start, values, lanes)
}

/// SimpleEngine: [`solve_rows`] for [`LANES`] right-hand sides at once, all zero before `start`.
fn solve_lanes(
    first: &[u32],
    row_start: &[usize],
    values: &[f32],
    start: usize,
    x: &mut [[f32; LANES]],
) {
    #[inline(always)]
    fn run(
        first: &[u32],
        row_start: &[usize],
        values: &[f32],
        start: usize,
        x: &mut [[f32; LANES]],
    ) {
        let n = first.len();
        for i in start..n {
            let fi = first[i] as usize;
            let from = fi.max(start);
            let row = &values[row_start[i] + from - fi..row_start[i] + i - fi + 1];
            let Some((pivot, row)) = row.split_last() else { continue };
            let (above, rest) = x.split_at_mut(i);
            let mut sum = rest[0];
            for (l, y) in row.iter().zip(&above[from..]) {
                subtract_scaled(&mut sum, y, *l);
            }
            for v in &mut sum {
                *v /= *pivot;
            }
            rest[0] = sum;
        }
        for i in (0..n).rev() {
            let fi = first[i] as usize;
            let row = &values[row_start[i]..row_start[i] + i - fi + 1];
            let Some((pivot, row)) = row.split_last() else { continue };
            let (above, rest) = x.split_at_mut(i);
            let mut xi = rest[0];
            for v in &mut xi {
                *v /= *pivot;
            }
            rest[0] = xi;
            for (l, y) in row.iter().zip(&mut above[fi..]) {
                subtract_scaled(y, &xi, *l);
            }
        }
    }
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide(
            first: &[u32],
            row_start: &[usize],
            values: &[f32],
            start: usize,
            x: &mut [[f32; LANES]],
        ) {
            run(first, row_start, values, start, x);
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(first, row_start, values, start, x) };
        }
    }
    run(first, row_start, values, start, x);
}

fn gather<T>(perm: &[u32], b: &[Vector], out: &mut [T], cast: impl Fn(Real) -> T) {
    for (o, &p) in out.chunks_exact_mut(DIM).zip(perm) {
        let v = b[p as usize];
        for (d, o) in o.iter_mut().enumerate() {
            *o = cast(v[d]);
        }
    }
}

fn scatter<T: Copy>(perm: &[u32], y: &[T], x: &mut [Vector], cast: impl Fn(T) -> Real) {
    for (y, &p) in y.chunks_exact(DIM).zip(perm) {
        for (d, y) in y.iter().enumerate() {
            x[p as usize][d] = cast(*y);
        }
    }
}

/// SimpleEngine: `L Lᵀ x = b` in place, on the widest vectors of the processor. The operations and
/// their order are the same on all of them, and so is the result.
fn solve_rows<T: Number>(first: &[u32], row_start: &[usize], values: &[T], x: &mut [T]) {
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide<T: Number>(first: &[u32], row_start: &[usize], values: &[T], x: &mut [T]) {
            solve_rows_with(first, row_start, values, x);
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(first, row_start, values, x) };
        }
    }
    solve_rows_with(first, row_start, values, x);
}

/// SimpleEngine: the rows of a particle share their first column, so they are read together, once per
/// pass over the unknowns.
#[inline(always)]
fn solve_rows_with<T: Number>(first: &[u32], row_start: &[usize], values: &[T], x: &mut [T]) {
    let blocks = first.len() / DIM;
    // Forward: L y = b.
    for b in 0..blocks {
        let i = b * DIM;
        let (left, corner) = particle_rows(first, row_start, values, i);
        let (above, own) = x.split_at_mut(i);
        let sums = dots(&left, &above[first[i] as usize..]);
        for d in 0..DIM {
            let mut sum = own[d] - sums[d];
            for e in 0..d {
                sum = sum - corner[d][e] * own[e];
            }
            own[d] = sum / corner[d][d];
        }
    }
    // Backward: Lᵀ x = y.
    for b in (0..blocks).rev() {
        let i = b * DIM;
        let (left, corner) = particle_rows(first, row_start, values, i);
        let (above, own) = x.split_at_mut(i);
        for d in (0..DIM).rev() {
            let mut sum = own[d];
            for e in d + 1..DIM {
                sum = sum - corner[e][d] * own[e];
            }
            own[d] = sum / corner[d][d];
        }
        subtract_rows(&mut above[first[i] as usize..], &left, own);
    }
}

/// SimpleEngine: the rows of the particle that starts at row `i`, up to its own columns, and the
/// triangle left of them. Plain loops here and below: a closure may stay a function of its own,
/// without the wide vectors of its caller.
#[inline(always)]
fn particle_rows<'a, T>(
    first: &[u32],
    row_start: &[usize],
    values: &'a [T],
    i: usize,
) -> ([&'a [T]; DIM], [&'a [T]; DIM]) {
    let common = i - first[i] as usize;
    let (mut left, mut corner): ([&[T]; DIM], [&[T]; DIM]) = ([&[]; DIM], [&[]; DIM]);
    for d in 0..DIM {
        let start = row_start[i + d];
        (left[d], corner[d]) = values[start..start + common + d + 1].split_at(common);
    }
    (left, corner)
}

/// SimpleEngine: `y −= Σ row · weight` over a particle's rows, in one pass.
#[inline(always)]
fn subtract_rows<T: Number>(y: &mut [T], rows: &[&[T]; DIM], weights: &[T]) {
    let mut w = [T::ZERO; DIM];
    w.copy_from_slice(&weights[..DIM]);
    #[cfg(feature = "dim2")]
    for ((y, a), b) in y.iter_mut().zip(rows[0]).zip(rows[1]) {
        *y = *y - (*a * w[0] + *b * w[1]);
    }
    #[cfg(feature = "dim3")]
    for (((y, a), b), c) in y.iter_mut().zip(rows[0]).zip(rows[1]).zip(rows[2]) {
        *y = *y - (*a * w[0] + *b * w[1] + *c * w[2]);
    }
}

/// SimpleEngine: the dot products of a particle's rows with `x`, sixteen terms at a time; the order
/// of the additions is fixed, the result is the same everywhere.
#[inline(always)]
fn dots<T: Number>(rows: &[&[T]; DIM], x: &[T]) -> [T; DIM] {
    #[inline(always)]
    fn add<T: Number>(sum: &mut [T; 16], a: &[T; 16], x: &[T; 16]) {
        for k in 0..16 {
            sum[k] = sum[k] + a[k] * x[k];
        }
    }
    let (x16, x_end) = x.as_chunks::<16>();
    let mut chunks: [(&[[T; 16]], &[T]); DIM] = [(&[], &[]); DIM];
    for (chunk, row) in chunks.iter_mut().zip(rows) {
        *chunk = row[..x.len()].as_chunks::<16>();
    }
    let rows = chunks;
    let mut sums = [[T::ZERO; 16]; DIM];
    let mut ends = [T::ZERO; DIM];
    #[cfg(feature = "dim2")]
    {
        for ((x, a), b) in x16.iter().zip(rows[0].0).zip(rows[1].0) {
            add(&mut sums[0], a, x);
            add(&mut sums[1], b, x);
        }
        for ((x, a), b) in x_end.iter().zip(rows[0].1).zip(rows[1].1) {
            ends[0] = ends[0] + *a * *x;
            ends[1] = ends[1] + *b * *x;
        }
    }
    #[cfg(feature = "dim3")]
    {
        for (((x, a), b), c) in x16.iter().zip(rows[0].0).zip(rows[1].0).zip(rows[2].0) {
            add(&mut sums[0], a, x);
            add(&mut sums[1], b, x);
            add(&mut sums[2], c, x);
        }
        for (((x, a), b), c) in x_end.iter().zip(rows[0].1).zip(rows[1].1).zip(rows[2].1) {
            ends[0] = ends[0] + *a * *x;
            ends[1] = ends[1] + *b * *x;
            ends[2] = ends[2] + *c * *x;
        }
    }
    for (end, acc) in ends.iter_mut().zip(&mut sums) {
        for width in [8, 4, 2, 1] {
            for k in 0..width {
                acc[k] = acc[k] + acc[k + width];
            }
        }
        *end = *end + acc[0];
    }
    ends
}

/// SimpleEngine: row-oriented Cholesky in place, on the widest vectors of the processor (see
/// [`solve_rows`]); `false` when the matrix is not positive definite.
fn factorize_rows<T: Number>(first: &[u32], row_start: &[usize], values: &mut [T]) -> bool {
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide<T: Number>(first: &[u32], row_start: &[usize], values: &mut [T]) -> bool {
            factorize_rows_with(first, row_start, values)
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(first, row_start, values) };
        }
    }
    factorize_rows_with(first, row_start, values)
}

#[inline(always)]
#[allow(clippy::neg_cmp_op_on_partial_ord)] // A NaN pivot must fail the factorization.
fn factorize_rows_with<T: Number>(
    first: &[u32],
    row_start: &[usize],
    values: &mut [T],
) -> bool {
    // Row `i` of `L` from the rows above it, all inside the envelope.
    for i in 0..first.len() {
        let fi = first[i] as usize;
        let (above, row) = values.split_at_mut(row_start[i]);
        let row = &mut row[..i - fi + 1];
        for j in fi..i {
            let fj = first[j] as usize;
            let other = &above[row_start[j]..row_start[j] + j - fj + 1];
            let k0 = fi.max(fj);
            let sum = row[j - fi] - dot(&row[k0 - fi..j - fi], &other[k0 - fj..j - fj]);
            row[j - fi] = sum / other[j - fj];
        }
        let left = &row[..i - fi];
        let diag = row[i - fi] - dot(left, left);
        if !(diag > T::ZERO) {
            return false;
        }
        row[i - fi] = diag.sqrt();
    }
    true
}

/// SimpleEngine: the two precisions of the solves.
trait Number:
    Copy
    + PartialOrd
    + core::ops::Add<Output = Self>
    + core::ops::Sub<Output = Self>
    + core::ops::Mul<Output = Self>
    + core::ops::Div<Output = Self>
{
    const ZERO: Self;
    fn sqrt(self) -> Self;
}

impl Number for f32 {
    const ZERO: Self = 0.0;
    fn sqrt(self) -> Self {
        f32::sqrt(self)
    }
}

impl Number for f64 {
    const ZERO: Self = 0.0;
    fn sqrt(self) -> Self {
        f64::sqrt(self)
    }
}

/// SimpleEngine: the dot product, sixteen terms at a time so that the processor's vectors serve;
/// the order of the additions is fixed, the result is the same everywhere.
#[inline(always)]
fn dot<T: Number>(a: &[T], b: &[T]) -> T {
    let (a16, a_end) = a.as_chunks::<16>();
    let (b16, b_end) = b.as_chunks::<16>();
    let mut acc = [T::ZERO; 16];
    for (x, y) in a16.iter().zip(b16) {
        for k in 0..16 {
            acc[k] = acc[k] + x[k] * y[k];
        }
    }
    let mut sum = T::ZERO;
    for (x, y) in a_end.iter().zip(b_end) {
        sum = sum + *x * *y;
    }
    for width in [8, 4, 2, 1] {
        for k in 0..width {
            acc[k] = acc[k] + acc[k + width];
        }
    }
    sum + acc[0]
}

/// The reverse Cuthill-McKee ordering of a graph (new index to node): a breadth-first order
/// from a pseudo-peripheral node, neighbors by ascending degree, reversed; one component
/// after another. Deterministic (ties broken by node index).
fn reverse_cuthill_mckee<'a>(n: usize, neighbors: impl Fn(usize) -> &'a [u32]) -> Vec<u32> {
    let degree = |v: usize| neighbors(v).len();
    let mut order: Vec<u32> = Vec::with_capacity(n);
    let mut visited = vec![false; n];
    let mut levels = vec![u32::MAX; n];
    let mut queue: Vec<u32> = Vec::new();
    let mut sorted: Vec<u32> = Vec::new();
    // Breadth-first levels from `start` (over the unvisited nodes): the last level's node of
    // least degree, and the eccentricity.
    let bfs = |start: usize, levels: &mut Vec<u32>, queue: &mut Vec<u32>, visited: &[bool]| {
        levels.fill(u32::MAX);
        queue.clear();
        queue.push(start as u32);
        levels[start] = 0;
        let mut head = 0;
        while head < queue.len() {
            let v = queue[head] as usize;
            head += 1;
            for &w in neighbors(v) {
                let w = w as usize;
                if !visited[w] && levels[w] == u32::MAX {
                    levels[w] = levels[v] + 1;
                    queue.push(w as u32);
                }
            }
        }
        let last = levels[queue[queue.len() - 1] as usize];
        let far = queue
            .iter()
            .copied()
            .filter(|&v| levels[v as usize] == last)
            .min_by_key(|&v| (degree(v as usize), v))
            .unwrap_or(start as u32);
        (far as usize, last)
    };
    let mut done = 0;
    while done < n {
        // The component's start: a pseudo-peripheral node found from its least-degree node.
        let mut start = (0..n)
            .filter(|&v| !visited[v])
            .min_by_key(|&v| (degree(v), v))
            .unwrap();
        let (mut far, mut ecc) = bfs(start, &mut levels, &mut queue, &visited);
        for _ in 0..4 {
            let (next, next_ecc) = bfs(far, &mut levels, &mut queue, &visited);
            if next_ecc <= ecc {
                break;
            }
            start = far;
            far = next;
            ecc = next_ecc;
        }
        let _ = (far, ecc);
        // Cuthill-McKee over the component.
        let component_start = order.len();
        order.push(start as u32);
        visited[start] = true;
        let mut head = component_start;
        while head < order.len() {
            let v = order[head] as usize;
            head += 1;
            sorted.clear();
            sorted.extend(
                neighbors(v)
                    .iter()
                    .copied()
                    .filter(|&w| !visited[w as usize]),
            );
            sorted.sort_unstable_by_key(|&w| (degree(w as usize), w));
            for &w in &sorted {
                if !visited[w as usize] {
                    visited[w as usize] = true;
                    order.push(w);
                }
            }
        }
        done = order.len();
    }
    order.reverse();
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamics::solver::soft_constraint::soft_element_constraint::outer_product;
    use crate::math::Matrix;

    /// A grid-shaped SPD block system (with a pinned row) solved through the skyline
    /// factorization must satisfy the system to solver accuracy, whatever the ordering did.
    #[test]
    fn skyline_solve_matches_the_system() {
        let (w, h) = (7usize, 5usize);
        let n = w * h;
        let id = |x: usize, y: usize| (y * w + x) as u32;
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if x + 1 < w {
                    pairs.push((id(x, y), id(x + 1, y)));
                }
                if y + 1 < h {
                    pairs.push((id(x, y), id(x, y + 1)));
                }
                if x + 1 < w && y + 1 < h {
                    pairs.push((id(x, y), id(x + 1, y + 1)));
                }
            }
        }
        let mut matrix = BlockMatrix::from_pairs(n, pairs.iter().copied());
        let mut seed = 987654321u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 33) as Real) / (u32::MAX as Real / 2.0) - 1.0
        };
        for r in 0..n {
            let idx = matrix.diagonal_index(r as u32) as usize;
            matrix.blocks[idx] = Matrix::IDENTITY * (1.0 + random().abs());
        }
        for &(a, b) in &pairs {
            let mut dir = Vector::ZERO;
            for d in 0..DIM {
                dir[d] = random();
            }
            let dir = dir.normalize();
            let block = outer_product(dir, dir) * (1.0 + random().abs());
            for (r, c) in [(a, b), (b, a)] {
                let idx = matrix.block_index(r, c) as usize;
                matrix.blocks[idx] += -block;
            }
            for r in [a, b] {
                let idx = matrix.diagonal_index(r) as usize;
                matrix.blocks[idx] += block;
            }
        }
        matrix.make_dirichlet(id(3, 2));

        let mut skyline = SkylineCholesky::new(&matrix);
        let mut seen = vec![false; n];
        for &p in &skyline.perm {
            assert!(!core::mem::replace(&mut seen[p as usize], true));
        }
        assert!(skyline.envelope_len() < n * DIM * (n * DIM + 1) / 2);
        assert!(skyline.factorize(&matrix));

        let rhs: Vec<Vector> = (0..n).map(|_| Vector::ONE * random()).collect();
        let mut x = vec![Vector::ZERO; n];
        skyline.solve(&rhs, &mut x);
        let mut ax = vec![Vector::ZERO; n];
        matrix.mul(&x, &mut ax);
        for k in 0..n {
            let err = (ax[k] - rhs[k]).length();
            assert!(err < 1.0e-4, "residual {err} at row {k}");
        }
        // SimpleEngine: exact but for the rounding of single precision.
        let pinned = id(3, 2) as usize;
        assert!((x[pinned] - rhs[pinned]).length() < 1.0e-7);
    }
}

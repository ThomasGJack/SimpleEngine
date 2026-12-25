//! SimpleEngine: a soft body followed along its lines, the cheap state of a body whose cells change
//! little. Everything here is in the frame of the kept matrix, which turns with the body.
//!
//! Every cell keeps the tangent of its force at its last exact state; only the cells that changed
//! by more than the slack since are computed again, so the error of a cell is of the second order
//! in the slack. The sum over the cells is `f = l − K d`: `d` the displacement since the matrix was
//! assembled, `K` the stiffness then, `l` a vector per particle that the refreshed cells correct.

use super::SoftFemSystem;
use super::soft_fem_system_assemble::{cell_shape, polar_strain, stress_of};
use super::soft_fem_system_elements::{FemCell, KeptCell};
use crate::alloc_prelude::*;
use crate::dynamics::solver::soft_constraint::narrow::{Narrow, narrow, widen};
use crate::dynamics::solver::soft_constraint::soft_element_constraint::{
    MAX_CONSTRAINT_PARTICLES, strain_rows_of,
};
use crate::math::{DIM, Matrix, Real, Vector};
use crate::utils::RotationOps;

/// Cells looked at side by side.
const LANES: usize = 8;

type Lanes = [f32; LANES];

/// Several cells side by side: what tells whether they changed.
#[derive(Copy, Clone, Debug)]
pub(super) struct CellBatch {
    vertices: [[u32; LANES]; MAX_CONSTRAINT_PARTICLES],
    coeffs: [[Lanes; DIM]; MAX_CONSTRAINT_PARTICLES],
    /// Deformation gradients at the assembly of the matrix and at the last exact state.
    kept: [[Lanes; DIM]; DIM],
    exact: [[Lanes; DIM]; DIM],
}

/// The step's matrix and the stiffness, block by block: four numbers per column of each.
type Pair = [[f32; 8]; DIM];

/// The state of the lines, kept from one step to the next.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    batches: Vec<CellBatch>,
    /// `l`, per particle.
    line: Vec<Vector>,
    pairs: Vec<Pair>,
    /// Particles in the frame of the matrix, and `(velocity, displacement)` per particle.
    turned: Vec<Narrow>,
    moves: Vec<Pair>,
    sums: Vec<[f32; 8]>,
    /// Cells to compute again.
    changed: Vec<u32>,
}

impl KeptCell {
    /// The stress the kept stiffness gives to a deformation gradient.
    #[inline]
    pub(super) fn linear_stress(&self, shape: &Matrix) -> Matrix {
        let strain = strain_rows_of(&(self.turn.transpose() * *shape));
        self.turn * stress_of(&(self.tangent * strain))
    }
}

#[allow(clippy::unnecessary_cast)]
fn set_lane(rows: &mut [[Lanes; DIM]; DIM], lane: usize, m: &Matrix) {
    for (i, row) in rows.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            cell[lane] = m.col(j)[i] as f32;
        }
    }
}

/// Fills `changed` with the cells that moved by more than `slack` from their last exact state, and
/// returns the largest change of any cell since the matrix was assembled.
fn scan(batches: &[CellBatch], x: &[Narrow], slack: f32, changed: &mut Vec<u32>) -> f32 {
    #[inline(always)]
    fn run(batches: &[CellBatch], x: &[Narrow], slack: f32, changed: &mut Vec<u32>) -> f32 {
        let mut largest: Lanes = [0.0; LANES];
        for (b, batch) in batches.iter().enumerate() {
            let mut shape = [[[0.0f32; LANES]; DIM]; DIM];
            for (vertices, coeffs) in batch.vertices.iter().zip(&batch.coeffs) {
                let mut at = [[0.0f32; LANES]; DIM];
                for lane in 0..LANES {
                    let v = x[vertices[lane] as usize];
                    for d in 0..DIM {
                        at[d][lane] = v[d];
                    }
                }
                for i in 0..DIM {
                    for j in 0..DIM {
                        for lane in 0..LANES {
                            shape[i][j][lane] += at[i][lane] * coeffs[j][lane];
                        }
                    }
                }
            }
            let mut moved: Lanes = [0.0; LANES];
            for i in 0..DIM {
                for j in 0..DIM {
                    for lane in 0..LANES {
                        let kept = (shape[i][j][lane] - batch.kept[i][j][lane]).abs();
                        let exact = (shape[i][j][lane] - batch.exact[i][j][lane]).abs();
                        largest[lane] = if kept > largest[lane] { kept } else { largest[lane] };
                        moved[lane] = if exact > moved[lane] { exact } else { moved[lane] };
                    }
                }
            }
            for (lane, moved) in moved.iter().enumerate() {
                if *moved > slack {
                    changed.push((b * LANES + lane) as u32);
                }
            }
        }
        largest.iter().fold(0.0, |a, b| a.max(*b))
    }
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide(batches: &[CellBatch], x: &[Narrow], slack: f32, changed: &mut Vec<u32>) -> f32 {
            run(batches, x, slack, changed)
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(batches, x, slack, changed) };
        }
    }
    run(batches, x, slack, changed)
}

/// `out = (A v | K d)` over the rows of the pattern, the two products side by side.
fn multiply(rows: &[u32], cols: &[u32], pairs: &[Pair], moves: &[Pair], out: &mut [[f32; 8]]) {
    #[inline(always)]
    fn run(rows: &[u32], cols: &[u32], pairs: &[Pair], moves: &[Pair], out: &mut [[f32; 8]]) {
        for (o, row) in out.iter_mut().zip(rows.windows(2)) {
            let range = row[0] as usize..row[1] as usize;
            let mut sums = [[0.0f32; 8]; DIM];
            for (pair, col) in pairs[range.clone()].iter().zip(&cols[range]) {
                let by = &moves[*col as usize];
                for d in 0..DIM {
                    for k in 0..8 {
                        sums[d][k] += pair[d][k] * by[d][k];
                    }
                }
            }
            let mut sum = sums[0];
            for s in &sums[1..] {
                for k in 0..8 {
                    sum[k] += s[k];
                }
            }
            *o = sum;
        }
    }
    #[cfg(all(target_arch = "x86_64", feature = "std"))]
    {
        #[target_feature(enable = "avx2")]
        fn wide(rows: &[u32], cols: &[u32], pairs: &[Pair], moves: &[Pair], out: &mut [[f32; 8]]) {
            run(rows, cols, pairs, moves, out);
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has these instructions.
            return unsafe { wide(rows, cols, pairs, moves, out) };
        }
    }
    run(rows, cols, pairs, moves, out);
}

impl SoftFemSystem {
    /// Takes the exact state just assembled as the one every line starts from.
    pub(super) fn start_line(&mut self) {
        let centre = self.centre();
        self.turned_position.clear();
        (self.turned_position).extend(self.position.iter().map(|x| *x - centre));
        self.kept_position.clone_from(&self.turned_position);
        self.kept.clear();
        self.on_line = self.slack > 0.0
            && self.springs.is_empty()
            && self.volume_cells.is_empty()
            && !self.has_dihedrals();
        for cell in &self.cells {
            let shape = cell_shape(cell, &self.turned_position);
            let turn = cell.rotation.to_mat();
            let mut kept = KeptCell {
                turn,
                tangent: cell.tangent,
                offset: Matrix::ZERO,
                rotation: cell.rotation,
                strain: cell.strain,
                inverted: cell.inverted,
            };
            if cell.mu > 0.0 && self.on_line {
                kept.offset = turn * stress_of(&cell.gradient()) - kept.linear_stress(&shape);
            }
            self.kept.push(kept);
        }
        let lines = &mut self.lines;
        lines.batches.clear();
        for (cells, first) in self.cells.chunks(LANES).zip((0..).step_by(LANES)) {
            // The missing cells of the last batch repeat its first one, which never tells more.
            let mut batch = CellBatch {
                vertices: [[0; LANES]; MAX_CONSTRAINT_PARTICLES],
                coeffs: [[[0.0; LANES]; DIM]; MAX_CONSTRAINT_PARTICLES],
                kept: [[[0.0; LANES]; DIM]; DIM],
                exact: [[[0.0; LANES]; DIM]; DIM],
            };
            for (lane, cell) in cells.iter().enumerate() {
                if cell.mu <= 0.0 {
                    continue;
                }
                for p in 0..MAX_CONSTRAINT_PARTICLES {
                    batch.vertices[p][lane] = cell.vertices[p];
                    let coeffs = narrow(cell.coeffs[p]);
                    for d in 0..DIM {
                        batch.coeffs[p][d][lane] = coeffs[d];
                    }
                }
                let shape = cell_shape(&self.cells[first + lane], &self.kept_position);
                set_lane(&mut batch.kept, lane, &shape);
            }
            batch.exact = batch.kept;
            lines.batches.push(batch);
        }
        if !self.on_line {
            return;
        }
        // At the start `d = 0`: the line is the exact force.
        lines.line.clone_from(&self.force);
        lines.pairs.clear();
        (lines.pairs).extend(self.matrix.blocks.iter().zip(&self.stiffness).map(|(a, k)| {
            core::array::from_fn(|d| {
                let (a, k) = (narrow(a.col(d)), narrow(k.col(d)));
                [a[0], a[1], a[2], a[3], k[0], k[1], k[2], k[3]]
            })
        }));
    }

    #[cfg(feature = "dim2")]
    fn has_dihedrals(&self) -> bool {
        false
    }

    #[cfg(feature = "dim3")]
    fn has_dihedrals(&self) -> bool {
        !self.dihedrals.is_empty()
    }

    /// Lists the cells to compute again at the particles' current place, and returns the largest
    /// change of any cell since the matrix was assembled, in strain or in radians.
    #[allow(clippy::unnecessary_cast)]
    pub(super) fn scan_cells(&mut self) -> Real {
        let lines = &mut self.lines;
        lines.turned.clear();
        (lines.turned).extend(self.turned_position.iter().map(|x| narrow(*x)));
        lines.changed.clear();
        scan(
            &lines.batches,
            &lines.turned,
            self.slack as f32,
            &mut lines.changed,
        ) as Real
    }

    /// Computes again the cells that [`Self::scan_cells`] listed.
    pub(super) fn refresh_cells(&mut self) {
        let lines = &mut self.lines;
        for &c in &lines.changed {
            let c = c as usize;
            let cell: &FemCell = &self.cells[c];
            let kept = &mut self.kept[c];
            let shape = cell_shape(cell, &self.turned_position);
            (kept.rotation, kept.strain) = polar_strain(&shape, kept.rotation);
            kept.inverted = shape.determinant() < 0.0;
            let stress = kept.rotation.to_mat() * stress_of(&cell.gradient_at(&kept.strain));
            let offset = stress - kept.linear_stress(&shape);
            for (p, w) in cell.vertices.iter().zip(&cell.coeffs) {
                lines.line[*p as usize] -= (offset - kept.offset) * *w;
            }
            kept.offset = offset;
            set_lane(&mut lines.batches[c / LANES].exact, c % LANES, &shape);
        }
    }

    /// The right-hand side of the predictor, `h f − (A − M) v`, in the frame of the matrix.
    #[allow(clippy::unnecessary_cast)]
    pub(super) fn line_rhs(&mut self, dt: Real) {
        let back = self.turn_of_matrix().to_mat().transpose();
        let lines = &mut self.lines;
        self.turned.clear();
        self.turned.extend(self.velocity.iter().map(|v| back * *v));
        lines.moves.clear();
        let places = self.turned_position.iter().zip(&self.kept_position);
        (lines.moves).extend(self.turned.iter().zip(places).map(|(v, (x, kept))| {
            let (v, d) = (narrow(*v), narrow(*x - *kept));
            core::array::from_fn(|k| [v[k], v[k], v[k], v[k], d[k], d[k], d[k], d[k]])
        }));
        lines.sums.resize(self.mass.len(), [0.0; 8]);
        let (rows, cols) = self.matrix.pattern();
        multiply(rows, cols, &lines.pairs, &lines.moves, &mut lines.sums);
        for (k, rhs) in self.rhs.iter_mut().enumerate() {
            if self.pinned[k] {
                *rhs = Vector::ZERO;
                continue;
            }
            let s = &lines.sums[k];
            let av = widen([s[0], s[1], s[2], s[3]]);
            let kd = widen([s[4], s[5], s[6], s[7]]);
            *rhs = (lines.line[k] - kd) * dt - av + self.turned[k] * self.mass[k];
        }
    }

    /// Brings the cells' rotation, strain and side up to date with their lines.
    pub(super) fn cells_from_line(&mut self) {
        if !self.on_line || self.kept.len() != self.cells.len() {
            return;
        }
        let turn = self.turn_of_matrix();
        for (cell, kept) in self.cells.iter_mut().zip(&self.kept) {
            cell.rotation = turn * kept.rotation;
            cell.strain = kept.strain;
            cell.inverted = kept.inverted;
        }
    }
}

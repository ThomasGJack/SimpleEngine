//! The step matrix: its factorization at the step start, and the response and column solves the constraints go through.

use super::super::soft_fem_skyline::{BATCH, SkylineCholesky};
use super::SoftFemSystem;
use crate::dynamics::SoftFemParameters;
use crate::dynamics::solver::soft_constraint::narrow::{Narrow, add_scaled, narrow, widen};
use crate::math::{DIM, Matrix, Real, Vector};
use crate::utils::RotationOps;

impl SoftFemSystem {
    /// Assembles `A` at the step's start and factorizes it: the operator the constraints
    /// answer through for the whole step (see [`Self::response`]). A direct skyline Cholesky
    /// up to `max_dense_dofs` degrees of freedom, the block-Jacobi PCG on the kept matrix above.
    pub fn factorize_step_matrix(&mut self, dt: Real, params: &SoftFemParameters) {
        // The same operator as the first substep's predict (same positions): kept for it.
        self.assemble_operator(dt);
        self.operator_fresh = true;
        // SimpleEngine: same matrix as the last factorization, which is kept.
        if self.step_version == self.matrix_version {
            return;
        }
        self.step_version = self.matrix_version;
        self.step_body = self.kept_body;
        self.step_matrix.clone_from(&self.matrix);
        let dofs = self.matrix.num_rows() * DIM;
        self.direct_valid = false;
        if dofs <= params.max_dense_dofs {
            let direct = self
                .direct
                .get_or_insert_with(|| SkylineCholesky::new(&self.step_matrix));
            self.direct_valid = direct.factorize(&self.step_matrix);
        }
        if !self.direct_valid {
            self.step_cg.update_preconditioner(&self.step_matrix);
        }
    }

    /// Solves `A_step x = b`.
    fn solve_step(&mut self, b: &[Vector], x: &mut [Vector], params: &SoftFemParameters) {
        if let (true, Some(direct)) = (self.direct_valid, self.direct.as_mut()) {
            direct.solve(b, x);
        } else {
            x.fill(Vector::ZERO);
            self.step_cg.solve(
                &self.step_matrix,
                b,
                x,
                params.linear_tolerance,
                params.max_linear_iterations,
            );
        }
    }

    /// The body's answer to a constraint: for its jacobian `entries` `(particle, gradient)` on
    /// this body, solves `A_step u = Jᵀ` into `out` (one vector per particle, zero when pinned)
    /// and returns the gain `J · u` (augmented inverse mass), like `Multibody::fill_jacobians`.
    pub fn response_into(
        &mut self,
        entries: impl Iterator<Item = (u32, Vector)> + Clone,
        out: &mut [Vector],
        params: &SoftFemParameters,
    ) -> Real {
        let n = self.num_particles();
        debug_assert_eq!(out.len(), n);
        let mut rhs = core::mem::take(&mut self.response_rhs);
        rhs.clear();
        rhs.resize(n, Vector::ZERO);
        let mut any = false;
        let turn = self.turn_of_step().to_mat();
        let back = turn.transpose();
        for (p, g) in entries.clone() {
            if !self.pinned[p as usize] {
                rhs[p as usize] += back * g;
                any = true;
            }
        }
        if !any {
            out.fill(Vector::ZERO);
            self.response_rhs = rhs;
            return 0.0;
        }
        self.solve_step(&rhs, out, params);
        for o in out.iter_mut() {
            *o = turn * *o;
        }
        let mut gain = 0.0;
        for (p, g) in entries {
            if !self.pinned[p as usize] {
                gain += g.dot(out[p as usize]);
            }
        }
        self.response_rhs = rhs;
        gain.max(0.0)
    }

    pub fn num_particles(&self) -> usize {
        self.mass.len()
    }

    /// Forgets the step's column responses.
    ///
    /// SimpleEngine: they stay as long as the step matrix does.
    pub fn clear_columns(&mut self) {
        let n = self.num_particles();
        if self.columns_version == self.step_version && self.column_of.len() == n {
            return;
        }
        self.columns_version = self.step_version;
        self.solved_columns = 0;
        self.column_of.clear();
        self.column_of.resize(n, u32::MAX);
        self.columns.clear();
        self.num_columns = 0;
    }

    /// Marks `particle` as constrained this step: [`Self::compute_columns`] then solves its `DIM`
    /// axis responses once, and its constraints combine them ([`Self::response_from_columns`])
    /// instead of solving on their own. A pinned particle answers nothing and is not loaded.
    pub fn load_particle(&mut self, particle: u32) {
        let p = particle as usize;
        if !self.pinned[p] && self.column_of[p] == u32::MAX {
            self.column_of[p] = self.num_columns as u32;
            self.num_columns += 1;
        }
    }

    /// Solves the axis responses of every loaded particle.
    pub fn compute_columns(&mut self, params: &SoftFemParameters) {
        let n = self.num_particles();
        let mut columns = core::mem::take(&mut self.columns);
        columns.resize(self.num_columns * DIM * n, [0.0; 4]);
        let mut answer = core::mem::take(&mut self.response);
        answer.resize(n, Vector::ZERO);
        // SimpleEngine: several particles at a time through the direct factorization.
        let mut first = self.solved_columns;
        if let (true, Some(direct)) = (self.direct_valid, self.direct.as_mut()) {
            while first < self.num_columns {
                let mut batch = [u32::MAX; BATCH];
                for (p, &column) in self.column_of.iter().enumerate() {
                    let column = column as usize;
                    if column >= first && column < first + BATCH {
                        batch[column - first] = p as u32;
                    }
                }
                let base = first * DIM;
                let count = (self.num_columns - first).min(BATCH) * DIM;
                if !direct.solve_units(&batch, |lane, p, d, value| {
                    if lane < count {
                        columns[(base + lane) * n + p][d] = value;
                    }
                }) {
                    break;
                }
                first += BATCH;
            }
        }
        for p in 0..n {
            let column = self.column_of[p];
            if column == u32::MAX || (column as usize) < first {
                continue;
            }
            for k in 0..DIM {
                let mut axis = Vector::ZERO;
                axis[k] = 1.0;
                let start = (column as usize * DIM + k) * n;
                // SimpleEngine: in the frame of the step matrix, so that a turning body keeps them.
                let mut rhs = core::mem::take(&mut self.response_rhs);
                rhs.clear();
                rhs.resize(n, Vector::ZERO);
                rhs[p] = axis;
                self.solve_step(&rhs, &mut answer, params);
                self.response_rhs = rhs;
                for (c, a) in columns[start..start + n].iter_mut().zip(&answer) {
                    *c = narrow(*a);
                }
            }
        }
        self.response = answer;
        self.columns = columns;
        self.solved_columns = self.num_columns;
    }

    /// The response of loaded `particle` to a unit impulse along axis `k`.
    #[inline]
    fn column(&self, particle: u32, k: usize) -> Option<&[Narrow]> {
        let column = self.column_of[particle as usize];
        if column == u32::MAX {
            return None;
        }
        let n = self.num_particles();
        let start = (column as usize * DIM + k) * n;
        Some(&self.columns[start..start + n])
    }

    /// [`Self::response_into`] from the column responses, `u = Σ C_p g_p` over the entries, with
    /// no solve; `None` when an entry's particle was not loaded (the caller solves).
    pub fn response_from_columns(
        &self,
        entries: impl Iterator<Item = (u32, Vector)> + Clone,
        out: &mut [Narrow],
    ) -> Option<Real> {
        debug_assert_eq!(out.len(), self.num_particles());
        out.fill([0.0; 4]);
        let mut any = false;
        let turn = self.turn_of_step().to_mat();
        let back = turn.transpose();
        for (p, g) in entries.clone() {
            if self.pinned[p as usize] {
                continue;
            }
            any = true;
            let g = narrow(back * g);
            for k in 0..DIM {
                if g[k] != 0.0 {
                    add_scaled(out, self.column(p, k)?, g[k]);
                }
            }
        }
        if !any {
            return Some(0.0);
        }
        let turn: [Narrow; DIM] = core::array::from_fn(|k| narrow(turn.col(k)));
        for o in out.iter_mut() {
            let v = *o;
            *o = core::array::from_fn(|r| {
                let mut sum = turn[0][r] * v[0];
                for k in 1..DIM {
                    sum += turn[k][r] * v[k];
                }
                sum
            });
        }
        let mut gain = 0.0;
        for (p, g) in entries {
            if !self.pinned[p as usize] {
                gain += g.dot(widen(out[p as usize]));
            }
        }
        Some(gain.max(0.0))
    }

    /// The `DIM` axis responses of loaded `particle`, copied into `out` (axis-major), and their
    /// values at the particle: the block `(A⁻¹)_pp`, the augmented inverse mass of a constraint
    /// acting on the particle alone (an attachment). `None` when the particle was not loaded.
    pub fn particle_block_from_columns(&self, particle: u32, out: &mut [Vector]) -> Option<Matrix> {
        let n = self.num_particles();
        debug_assert_eq!(out.len(), DIM * n);
        let mut inv_mass = Matrix::ZERO;
        if self.pinned[particle as usize] {
            out.fill(Vector::ZERO);
            return Some(inv_mass);
        }
        // SimpleEngine: the response to world axis `k` combines those of the kept frame's axes.
        let turn = self.turn_of_step().to_mat();
        let back = turn.transpose();
        for k in 0..DIM {
            let axis = back.col(k);
            let answer = &mut out[k * n..(k + 1) * n];
            answer.fill(Vector::ZERO);
            for a in 0..DIM {
                let column = self.column(particle, a)?;
                for (o, c) in answer.iter_mut().zip(column) {
                    *o += widen(*c) * axis[a];
                }
            }
            for o in answer.iter_mut() {
                *o = turn * *o;
            }
            *inv_mass.col_mut(k) = answer[particle as usize];
        }
        // The block is symmetric up to the solve's accuracy: symmetrize it so the constraint's
        // inverse stays consistent with the responses.
        Some((inv_mass + inv_mass.transpose()) * 0.5)
    }
}

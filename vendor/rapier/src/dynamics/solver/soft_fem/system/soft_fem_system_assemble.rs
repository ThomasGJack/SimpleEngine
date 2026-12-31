//! The per-substep work: reading the particle state, assembling `A` and the elastic force, the predictor solve and the writeback to the soft body.

use super::super::soft_fem_sparse::lanes;
use super::SoftFemSystem;
use super::soft_fem_system_elements::FemCell;
use crate::alloc_prelude::*;
use crate::dynamics::SoftBody;
use crate::dynamics::soft_body::soft_body_shape_matching::extract_rotation;
use crate::dynamics::solver::soft_constraint::soft_constraints_set::{
    plastic_flow, total_tensile_strain,
};
#[cfg(feature = "dim3")]
use crate::dynamics::solver::soft_constraint::soft_element_constraint::dihedral_gradients;
use crate::dynamics::solver::soft_constraint::soft_element_constraint::{
    MAX_CONSTRAINT_PARTICLES, NeoHookeanConstraint, STIFFNESS_UPDATE_STRAIN, STRAIN_ROWS,
    StrainVector, outer_product, strain_pairs, strain_rows_of,
};
use crate::dynamics::solver::solver_body::SolverBodies;
use crate::math::{DIM, Matrix, Real, Rotation, Vector};
use crate::utils::RotationOps;
#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use simba::scalar::{ComplexField as _, RealField as _};

/// SimpleEngine: change of a cell, in strain and in radians, past which the operator is
/// assembled again.
const KEPT_CHANGE: Real = 0.005;

/// SimpleEngine: the same once the body may follow its lines, per unit of slack.
const KEPT_PER_SLACK: Real = 10.0 / 3.0;

/// SimpleEngine: the least of it for such a body. Its forces stay as exact whatever this value: an
/// older matrix only changes how each step nears the equilibrium. Past 0.05, falls end farther from
/// the full computation (22 mm on average at 0.075, 15 here, 12 with the slack alone).
const KEPT_ON_LINES: Real = 0.035;

/// SimpleEngine: the deformation gradient of a cell, its particles at `x`.
#[inline(always)]
pub(super) fn cell_shape(cell: &FemCell, x: &[Vector]) -> Matrix {
    let x: [Vector; MAX_CONSTRAINT_PARTICLES] =
        core::array::from_fn(|k| x[cell.vertices[k] as usize]);
    SoftBody::cell_edge_matrix(x) * cell.inv_rest_matrix
}

/// SimpleEngine: the rotation of a deformation gradient (searched from `guess`) and its strain in
/// that rotation's frame.
#[inline]
pub(super) fn polar_strain(f: &Matrix, guess: Rotation) -> (Rotation, StrainVector) {
    let rotation = extract_rotation(*f, guess);
    let s = rotation.inverse().to_mat() * *f;
    (rotation, strain_rows_of(&(s - Matrix::IDENTITY)))
}

/// SimpleEngine: strain rows' gradient as a symmetric matrix, the shear terms halved.
#[inline(always)]
pub(super) fn stress_of(gradient: &StrainVector) -> Matrix {
    let mut stress = Matrix::ZERO;
    for (r, &(i, j)) in strain_pairs().iter().enumerate() {
        let half = if i == j { 1.0 } else { 0.5 };
        stress.col_mut(j)[i] = gradient[r] * half;
        stress.col_mut(i)[j] = gradient[r] * half;
    }
    stress
}

/// SimpleEngine: the matrix whose columns are given on four lanes.
#[inline(always)]
fn matrix_of(columns: &[[Real; 4]; DIM]) -> Matrix {
    let of = |d: usize| Vector::from_slice(&columns[d][..DIM]);
    #[cfg(feature = "dim2")]
    return Matrix::from_cols(of(0), of(1));
    #[cfg(feature = "dim3")]
    return Matrix::from_cols(of(0), of(1), of(2));
}

impl FemCell {
    /// SimpleEngine: derivative of the energy at the cell's strain.
    pub(super) fn gradient(&self) -> StrainVector {
        self.gradient_at(&self.strain)
    }

    /// Stable Neo-Hookean (Smith et al. 2018), whose energy is defined and bounded below for
    /// inverted cells, or linear elasticity in the cell's rotation-free frame.
    #[inline]
    pub(super) fn gradient_at(&self, strain: &StrainVector) -> StrainVector {
        if self.neo_hookean {
            NeoHookeanConstraint::gradient(self.mu, self.lambda + self.mu, strain).2
        } else {
            self.tangent * *strain
        }
    }
}

impl SoftFemSystem {
    /// Reads the particles' state from their solver bodies.
    fn read_state(&mut self, bodies: &SolverBodies) {
        for (k, &slot) in self.slots.iter().enumerate() {
            if slot != u32::MAX {
                self.position[k] = bodies.get_pose(slot).translation;
                self.velocity[k] = bodies.get_vel(slot).linear;
            }
        }
    }

    /// Assembles `A = M + (h² + h β) K` and the elastic force at the current positions; pinned
    /// degrees of freedom become Dirichlet rows, with their coupling to the free rows
    /// (`Σ_{q pinned} A_pq v_q`) kept for the right-hand side; a step's first substep reuses it.
    ///
    /// SimpleEngine: while no cell turned or strained by more than [`KEPT_CHANGE`] since the last
    /// assembly, the matrix is kept and only the force, always exact, is refilled. The matrix only
    /// says how fast a step approaches the equilibrium, not where the equilibrium is.
    pub(super) fn assemble_operator(&mut self, dt: Real) {
        if self.operator_holds(dt) {
            self.follow_body();
            let kept = if self.slack > 0.0 {
                KEPT_ON_LINES.max(self.slack * KEPT_PER_SLACK)
            } else {
                KEPT_CHANGE
            };
            let still = self.scan_cells() <= kept;
            if still && self.on_line {
                self.refresh_cells();
                return;
            }
            self.force.fill(Vector::ZERO);
            self.update_cells();
            if still {
                return;
            }
        } else {
            self.force.fill(Vector::ZERO);
            self.update_cells();
        }
        self.kept_body = self.body;
        self.matrix_version += 1;
        self.matrix.clear_values();
        self.stiffness.clear();
        self.stiffness
            .resize(self.matrix.blocks.len(), Matrix::ZERO);
        for (k, m) in self.mass.iter().enumerate() {
            let idx = self.matrix.diagonal_index(k as u32) as usize;
            self.matrix.blocks[idx] = Matrix::IDENTITY * *m;
        }
        self.assemble_cells(dt);
        self.kept_dt = dt;
        self.start_line();

        self.assemble_springs(dt);
        #[cfg(feature = "dim3")]
        self.assemble_dihedrals(dt);
        self.assemble_volume_cells(dt);

        // The pinned particles' coupling to the free rows (`A_pq = A_qpᵀ`), then their Dirichlet
        // rows.
        self.pinned_coupling.clear();
        self.pinned_coupling.resize(self.mass.len(), Vector::ZERO);
        for (k, &pinned) in self.pinned.iter().enumerate() {
            if pinned {
                let v = self.velocity[k];
                let coupling = &mut self.pinned_coupling;
                self.matrix.for_each_block_of_row(k as u32, |col, block| {
                    if col as usize != k {
                        coupling[col as usize] += block.transpose() * v;
                    }
                });
                self.matrix.make_dirichlet(k as u32);
            }
        }
        self.cg.update_preconditioner(&self.matrix);
    }

    /// Adds the cells' tangents to the matrix. SimpleEngine: on the widest vectors of the processor,
    /// same result.
    fn assemble_cells(&mut self, dt: Real) {
        #[cfg(all(target_arch = "x86_64", feature = "std"))]
        {
            #[target_feature(enable = "avx2")]
            fn wide(system: &mut SoftFemSystem, dt: Real) {
                system.add_cells(dt);
            }
            if std::is_x86_feature_detected!("avx2") {
                // SAFETY: the processor has these instructions.
                return unsafe { wide(self, dt) };
            }
        }
        self.add_cells(dt);
    }

    #[inline(always)]
    fn add_cells(&mut self, dt: Real) {
        for (ci, cell) in self.cells.iter().enumerate() {
            if cell.mu <= 0.0 {
                continue;
            }
            let rotation = cell.rotation.to_mat();
            // SimpleEngine: by whole columns, the sums in the order of the matrix products.
            let axes: [[Real; 4]; DIM] = core::array::from_fn(|d| lanes(rotation.col(d)));
            let jacobians: [[[Real; 4]; STRAIN_ROWS]; MAX_CONSTRAINT_PARTICLES] =
                core::array::from_fn(|p| {
                    let c = cell.coeffs[p];
                    core::array::from_fn(|r| {
                        // The strain-constraint gradient of the row, turned.
                        let (a, b) = strain_pairs()[r];
                        if a == b {
                            axes[a].map(|x| x * c[a])
                        } else {
                            let (by_a, by_b) = (0.5 * c[b], 0.5 * c[a]);
                            core::array::from_fn(|l| axes[a][l] * by_a + axes[b][l] * by_b)
                        }
                    })
                });
            let tangent: [[Real; 8]; STRAIN_ROWS] = core::array::from_fn(|k| {
                core::array::from_fn(|r| if r < STRAIN_ROWS { cell.tangent[(r, k)] } else { 0.0 })
            });
            // Tangent `K_pq = Σᵣₛ Hᵣₛ g̃ᵣ[p] g̃ₛ[q]ᵀ = J_p H J_qᵀ`, scaled by `h² + h β` (the
            // stiffness and its Rayleigh damping share the same matrix); `K_qp = K_pqᵀ`.
            let scale = dt * dt + dt * cell.beta;
            let blocks = &self.cell_blocks[ci];
            for q in 0..MAX_CONSTRAINT_PARTICLES {
                // Plain loops: a closure may stay a function of its own, without the wide vectors.
                let mut hq = [[0.0; 8]; DIM];
                for (d, column) in hq.iter_mut().enumerate() {
                    for k in 0..STRAIN_ROWS {
                        let by = jacobians[q][k][d];
                        for l in 0..8 {
                            column[l] += tangent[k][l] * by;
                        }
                    }
                }
                for p in 0..=q {
                    let slot = blocks[p * MAX_CONSTRAINT_PARTICLES + q];
                    if slot == u32::MAX {
                        continue;
                    }
                    let mut columns = [[0.0; 4]; DIM];
                    for (d, column) in columns.iter_mut().enumerate() {
                        for k in 0..STRAIN_ROWS {
                            let by = hq[d][k];
                            for l in 0..4 {
                                column[l] += jacobians[p][k][l] * by;
                            }
                        }
                    }
                    let raw = matrix_of(&columns);
                    let block = raw * scale;
                    self.stiffness[slot as usize] += raw;
                    self.matrix.blocks[slot as usize] += block;
                    if p != q {
                        let mirror = blocks[q * MAX_CONSTRAINT_PARTICLES + p];
                        self.stiffness[mirror as usize] += raw.transpose();
                        self.matrix.blocks[mirror as usize] += block.transpose();
                    }
                }
            }
        }
    }

    /// SimpleEngine: the centre of mass of the body.
    pub(super) fn centre(&self) -> Vector {
        let (mut sum, mut mass) = (Vector::ZERO, 0.0);
        for (x, m) in self.position.iter().zip(&self.mass) {
            sum += *x * *m;
            mass += *m;
        }
        sum * crate::utils::inv(mass)
    }

    /// SimpleEngine: finds how the body as a whole turned since the matrix was assembled (the
    /// rotation nearest to its particles' motion) and puts the particles back in the frame of the
    /// matrix.
    fn follow_body(&mut self) {
        let centre = self.centre();
        let mut sum = Matrix::ZERO;
        for ((x, y), m) in self
            .position
            .iter()
            .zip(&self.kept_position)
            .zip(&self.mass)
        {
            sum += outer_product((*x - centre) * *m, *y);
        }
        self.body = extract_rotation(sum, self.turn_of_matrix()) * self.kept_body;
        let back = self.turn_of_matrix().to_mat().transpose();
        self.turned_position.clear();
        (self.turned_position).extend(self.position.iter().map(|x| back * (*x - centre)));
    }

    /// SimpleEngine: rotation from the frame of `matrix` to the world.
    pub(super) fn turn_of_matrix(&self) -> Rotation {
        self.body * self.kept_body.inverse()
    }

    /// SimpleEngine: rotation from the frame of `step_matrix` to the world.
    pub(super) fn turn_of_step(&self) -> Rotation {
        self.body * self.step_body.inverse()
    }

    /// SimpleEngine: whether the matrix last assembled still stands for the current cells.
    fn operator_holds(&self, dt: Real) -> bool {
        if self.kept.len() != self.cells.len()
            || self.kept_dt != dt
            || !self.springs.is_empty()
            || !self.volume_cells.is_empty()
        {
            return false;
        }
        #[cfg(feature = "dim3")]
        if !self.dihedrals.is_empty() {
            return false;
        }
        // A moving pinned particle pushes through the couplings, gone from the kept matrix.
        if (self.pinned.iter().zip(&self.velocity)).any(|(p, v)| *p && *v != Vector::ZERO) {
            return false;
        }
        true
    }

    /// Updates every cell's rotation, strain and tangent, and accumulates its elastic force.
    fn update_cells(&mut self) {
        for cell in &mut self.cells {
            if cell.mu <= 0.0 {
                continue;
            }
            let f = cell_shape(cell, &self.position);
            cell.inverted = f.determinant() < 0.0;
            (cell.rotation, cell.strain) = polar_strain(&f, cell.rotation);
            if cell.neo_hookean {
                // The tangent is floored mode-wise at the rest curvature so one implicit step per
                // substep needs no line search.
                let stale = (cell.strain - cell.tangent_strain)
                    .iter()
                    .any(|d| d.abs() > STIFFNESS_UPDATE_STRAIN);
                if stale {
                    let lambda = cell.lambda + cell.mu;
                    let (s, kappa, _) =
                        NeoHookeanConstraint::gradient(cell.mu, lambda, &cell.strain);
                    cell.tangent = NeoHookeanConstraint::hessian(cell.mu, lambda, &s, kappa);
                    cell.tangent_strain = cell.strain;
                }
            }
            // Elastic force `f_p = −Σᵣ g̃ᵣ[p] gradᵣ`. SimpleEngine: with `gᵣ[p]` the symmetric part of
            // `e_i ⊗ c_p` for the row `r = (i, j)`, the sum is `R G c_p`, `G` the gradient as a
            // symmetric matrix whose shear terms are halved.
            let stress = cell.rotation.to_mat() * stress_of(&cell.gradient());
            for p in 0..MAX_CONSTRAINT_PARTICLES {
                self.force[cell.vertices[p] as usize] -= stress * cell.coeffs[p];
            }
        }
    }

    /// The predictor's right-hand side `b = h f − (A − M) v` from the assembled operator and
    /// the current velocities.
    fn assemble_rhs(&mut self, dt: Real) {
        // SimpleEngine: in the frame of the kept matrix.
        if self.on_line {
            self.line_rhs(dt);
            return;
        }
        let back = self.turn_of_matrix().to_mat().transpose();
        self.turned.clear();
        self.turned.extend(self.velocity.iter().map(|v| back * *v));
        self.matrix.mul(&self.turned, &mut self.rhs);
        for k in 0..self.rhs.len() {
            self.rhs[k] = back * (self.force[k] * dt - self.pinned_coupling[k]) - self.rhs[k]
                + self.turned[k] * self.mass[k];
        }
        for (k, &pinned) in self.pinned.iter().enumerate() {
            if pinned {
                self.rhs[k] = Vector::ZERO;
            }
        }
    }

    /// Accumulates the volume elements' force and Gauss-Newton tangent.
    fn assemble_volume_cells(&mut self, dt: Real) {
        for element in &self.volume_cells {
            if element.stiffness <= 0.0 {
                continue;
            }
            let cell = &self.cells[element.cell as usize];
            let x: [Vector; MAX_CONSTRAINT_PARTICLES] =
                core::array::from_fn(|k| self.position[cell.vertices[k] as usize]);
            let c = SoftBody::cell_volume(x) - element.rest_volume;
            let grad = SoftBody::cell_volume_gradients(x);
            for k in 0..MAX_CONSTRAINT_PARTICLES {
                self.force[cell.vertices[k] as usize] -= grad[k] * (element.stiffness * c);
            }
            let scale = element.stiffness * (dt * dt + dt * element.beta);
            let blocks = &self.cell_blocks[element.cell as usize];
            for p in 0..MAX_CONSTRAINT_PARTICLES {
                for q in 0..MAX_CONSTRAINT_PARTICLES {
                    let slot = blocks[p * MAX_CONSTRAINT_PARTICLES + q];
                    if slot != u32::MAX {
                        self.matrix.blocks[slot as usize] +=
                            outer_product(grad[p], grad[q]) * scale;
                    }
                }
            }
        }
    }

    /// Accumulates the distance elements' force and Gauss-Newton tangent.
    fn assemble_springs(&mut self, dt: Real) {
        for spring in &self.springs {
            if spring.stiffness <= 0.0 {
                continue;
            }
            let a = spring.vertices[0] as usize;
            let b = spring.vertices[1] as usize;
            let d = self.position[b] - self.position[a];
            let length = d.length();
            if length < 1.0e-9 {
                continue;
            }
            let c = length - spring.rest_length;
            if spring.tension_only && c <= 0.0 {
                continue;
            }
            let n = d / length;
            let force = n * (spring.stiffness * c);
            self.force[a] += force;
            self.force[b] -= force;

            let block = outer_product(n, n) * (spring.stiffness * (dt * dt + dt * spring.beta));
            for (k, &slot) in spring.blocks.iter().enumerate() {
                if slot != u32::MAX {
                    // Diagonal blocks (k = 0, 3) get `+k nnᵀ`, off-diagonal ones `−k nnᵀ`.
                    let sign = if k == 0 || k == 3 { 1.0 } else { -1.0 };
                    self.matrix.blocks[slot as usize] += block * sign;
                }
            }
        }
    }

    /// Accumulates the dihedral elements' force and Gauss-Newton tangent.
    #[cfg(feature = "dim3")]
    fn assemble_dihedrals(&mut self, dt: Real) {
        for dihedral in &self.dihedrals {
            if dihedral.stiffness <= 0.0 {
                continue;
            }
            let pos: [Vector; 4] =
                core::array::from_fn(|k| self.position[dihedral.vertices[k] as usize]);
            let mut grad = [Vector::ZERO; 4];
            let c = dihedral_gradients(&pos, dihedral.rest_angle, &mut grad);
            for k in 0..4 {
                self.force[dihedral.vertices[k] as usize] -= grad[k] * (dihedral.stiffness * c);
            }
            let scale = dihedral.stiffness * (dt * dt + dt * dihedral.beta);
            for p in 0..4 {
                for q in 0..4 {
                    let slot = dihedral.blocks[p * 4 + q];
                    if slot != u32::MAX {
                        self.matrix.blocks[slot as usize] +=
                            outer_product(grad[p], grad[q]) * scale;
                    }
                }
            }
        }
    }

    /// The implicit elastic step of one substep: assemble, solve `A Δv = b`, and add `Δv` to the
    /// particles' solver velocities. Returns the conjugate-gradient iteration count.
    pub fn predict(
        &mut self,
        bodies: &mut SolverBodies,
        dt: Real,
        tolerance: Real,
        max_iterations: usize,
    ) -> usize {
        self.read_state(bodies);
        // The step-start factorization assembled this operator at these same positions (the
        // substep only changed the velocities): reused by the first substep.
        if !core::mem::take(&mut self.operator_fresh) {
            self.assemble_operator(dt);
        }
        self.assemble_rhs(dt);
        // Started from zero, never warm-started: a truncated CG converges the smooth modes first,
        // so a partial solve is an under-relaxed step, while a stale start leaves high-frequency
        // content the truncation never removes and pumps energy into a stiff body.
        self.delta.fill(Vector::ZERO);
        // SimpleEngine: solved in the frame of the kept matrix.
        let turn = self.turn_of_matrix().to_mat();
        // SimpleEngine: the step's factorization is the one of this very matrix.
        let iterations = match self.direct.as_mut() {
            Some(direct) if self.direct_valid && self.step_version == self.matrix_version => {
                direct.solve(&self.rhs, &mut self.delta);
                0
            }
            _ => self.cg.solve(
                &self.matrix,
                &self.rhs,
                &mut self.delta,
                tolerance,
                max_iterations,
            ),
        };
        for (k, &slot) in self.slots.iter().enumerate() {
            if slot != u32::MAX && !self.pinned[k] {
                bodies.vels[slot as usize].linear += turn * self.delta[k];
            }
        }
        iterations
    }

    /// Writes back what the soft body keeps across steps: each cell's warm-started polar rotation,
    /// the step's plastic flow, and the tearing marks of elements strained past `tear_strain`
    /// (the FEM counterpart of `SoftConstraintsSet::writeback_constraints`).
    pub fn writeback(&mut self, sb: &mut SoftBody, step_dt: Real) {
        self.cells_from_line();
        let material = sb.material;
        let plastic = material.plastic_yield > 0.0 && material.plastic_creep > 0.0;
        let mut flowing = false;
        let mut torn = false;
        // The interior strength reads the particles' flags: taken before the cells are borrowed.
        let cell_resistance: Vec<Real> = if material.tear_strain.is_some() {
            sb.cells
                .iter()
                .map(|c| sb.effective_tear_resistance(c.tear_resistance, &c.vertices))
                .collect()
        } else {
            Vec::new()
        };
        let edge_resistance: Vec<Real> = if material.tears() {
            sb.edges
                .iter()
                .map(|e| sb.effective_tear_resistance(e.tear_resistance, &e.vertices))
                .collect()
        } else {
            Vec::new()
        };
        for ((cell, out), ci) in self.cells.iter().zip(sb.cells.iter_mut()).zip(0..) {
            out.rotation = cell.rotation;
            if cell.mu <= 0.0 {
                continue;
            }
            // SimpleEngine: a cell that neither flows nor tears needs no strain.
            if !plastic && material.tear_strain.is_none() {
                continue;
            }
            // The tear strain counts the plastic stretch, as it stood before this step's flow.
            let tensile = total_tensile_strain(&cell.strain, &out.plastic_stretch);
            if plastic {
                let rest0: [Vector; MAX_CONSTRAINT_PARTICLES] = core::array::from_fn(|k| {
                    sb.particles[out.vertices[k] as usize].initial_rest_position
                });
                if plastic_flow(out, &cell.strain, cell.inverted, &rest0, &material, step_dt) {
                    flowing = true;
                }
            }
            if material.tear_strain.is_some() {
                let load =
                    material.cell_tear_load(tensile) * crate::utils::inv(cell_resistance[ci]);
                out.stress = material.smooth_stress(out.stress, load, step_dt);
                if out.stress > 1.0 {
                    out.torn = true;
                    torn = true;
                }
            }
        }
        let edge_plasticity =
            material.edge_plastic_yield > 0.0 && material.edge_plastic_creep > 0.0;
        #[cfg(feature = "dim3")]
        if edge_plasticity {
            for (dihedral, d) in self.dihedrals.iter().zip(sb.dihedrals.iter_mut()) {
                let pos: [Vector; 4] =
                    core::array::from_fn(|k| self.position[dihedral.vertices[k] as usize]);
                let mut grad = [Vector::ZERO; 4];
                let angle = d.rest_angle + dihedral_gradients(&pos, d.rest_angle, &mut grad);
                if d.plastic_flow(angle, &material, step_dt) {
                    flowing = true;
                }
            }
        }
        if material.tears() || edge_plasticity {
            for ((spring, edge), ei) in self.springs.iter().zip(sb.edges.iter_mut()).zip(0..) {
                if spring.rest_length <= 0.0 {
                    continue;
                }
                let d = self.position[spring.vertices[1] as usize]
                    - self.position[spring.vertices[0] as usize];
                let length = d.length();
                if edge.plastic_flow(length, &material, step_dt) {
                    flowing = true;
                }
                if !material.tears() {
                    continue;
                }
                // The elastic force of the implicit step's end state, resisting stretching; the
                // stretch is measured against the initial rest length (plastic flow counts).
                let force = spring.stiffness * (length - spring.rest_length).max(0.0);
                let load = material.edge_tear_load(length, edge.initial_rest_length(), force)
                    * crate::utils::inv(edge_resistance[ei]);
                edge.stress = material.smooth_stress(edge.stress, load, step_dt);
                if edge.stress > 1.0 {
                    edge.torn = true;
                    torn = true;
                }
            }
        }
        sb.plastic_flowing |= flowing;
        sb.tearing_pending |= torn;
    }
}

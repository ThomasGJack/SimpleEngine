//! Solveur de référence sur CPU (double précision) : mêmes étapes que les shaders WGSL.
//! Sert aux tests, au débogage et aux machines sans GPU.

// Boucles indexées : même écriture que les shaders WGSL (un fil par sommet).
#![allow(clippy::needless_range_loop)]

use glam::{DVec3, Vec3};

use crate::energy::{EnergyInput, gradient};
use crate::nedo::{NedoHistory, NedoWeights, forward_cpu};
use crate::{Capsule, ClothAir, ClothModel, ClothParams, SolverKind};

/// Simulation d'un vêtement sur CPU.
#[derive(Debug, Clone)]
pub struct CpuCloth {
    model: ClothModel,
    params: ClothParams,
    weights: Option<NedoWeights>,
    history: Option<NedoHistory>,
    x: Vec<DVec3>,
    v: Vec<DVec3>,
    v_prev: Vec<DVec3>,
    diag: Vec<f64>,
    pin_indices: Vec<usize>,
    air: Option<ClothAir>,
}

impl CpuCloth {
    /// Nouveau tissu au repos. Sans `weights`, le solveur classique est utilisé.
    #[must_use]
    pub fn new(model: ClothModel, params: ClothParams, weights: Option<NedoWeights>) -> Self {
        let x: Vec<DVec3> = model.rest.iter().map(|p| p.as_dvec3()).collect();
        let n = x.len();
        let diag = model
            .stretch_diagonal(params.tri_ke, params.tri_ka)
            .into_iter()
            .map(f64::from)
            .collect();
        let pin_indices = (0..n).filter(|&i| model.pinned[i]).collect();
        Self {
            model,
            params,
            weights,
            history: None,
            v: vec![DVec3::ZERO; n],
            v_prev: vec![DVec3::ZERO; n],
            x,
            diag,
            pin_indices,
            air: None,
        }
    }

    /// `true` si l'optimiseur appris NeDO est utilisé.
    #[must_use]
    pub fn uses_nedo(&self) -> bool {
        self.weights.is_some() && self.params.solver != SolverKind::Classique
    }

    /// Positions actuelles.
    #[must_use]
    pub fn positions(&self) -> Vec<Vec3> {
        self.x.iter().map(|p| p.as_vec3()).collect()
    }

    /// Géométrie simulée.
    #[must_use]
    pub fn model(&self) -> &ClothModel {
        &self.model
    }

    /// Place le tissu (téléportation : vitesses remises à zéro).
    pub fn set_positions(&mut self, x: &[Vec3]) {
        for (dst, src) in self.x.iter_mut().zip(x) {
            *dst = src.as_dvec3();
        }
        self.v.fill(DVec3::ZERO);
        self.v_prev.fill(DVec3::ZERO);
    }

    /// Air qui souffle pendant les pas suivants ; `None` : tissu dans le vide (phase 32).
    pub fn set_air(&mut self, air: Option<ClothAir>) {
        self.air = air;
    }

    /// Vitesse donnée par l'air au sommet `i` pendant un sous-pas.
    fn blown(&self, i: usize, mass: f64, dt: f64) -> DVec3 {
        let Some(air) = &self.air else {
            return DVec3::ZERO;
        };
        let [
            [wx, wy, wz, normal],
            [ax, ay, az, phase],
            [kx, ky, kz, along],
        ] = air.uniforms().map(|row| row.map(f64::from));
        let faces = &self.model.vertex_faces;
        let sum: DVec3 = faces.items[faces.ptr[i] as usize..faces.ptr[i + 1] as usize]
            .iter()
            .map(|corner| {
                let [a, b, c] = self.model.faces[*corner as usize / 3].map(|v| self.x[v as usize]);
                (b - a).cross(c - a)
            })
            .sum();
        let len = sum.length();
        if len < 1e-12 {
            return DVec3::ZERO;
        }
        let n = sum / len;
        let wave = (DVec3::new(kx, ky, kz).dot(self.x[i]) - phase).sin();
        let rel = DVec3::new(wx, wy, wz) + DVec3::new(ax, ay, az) * wave - self.v[i];
        let across = n * rel.dot(n);
        let load = len / 6.0 / mass * rel.length() * dt;
        let (q, r) = (normal * load, along * load);
        across * (q / (1.0 + q)) + (rel - across) * (r / (1.0 + r))
    }

    fn project(&self, p: DVec3, capsules: &[Capsule]) -> DVec3 {
        let mut q = p.as_vec3();
        for c in capsules {
            q = c.push_out(q, 0.0);
        }
        if (q - p.as_vec3()).length_squared() > 0.0 {
            q.as_dvec3()
        } else {
            p
        }
    }

    /// Un sous-pas de `params.dt`. `pins` : cible de chaque sommet épinglé (ordre croissant
    /// des indices) ; `capsules` : corps.
    pub fn step(&mut self, pins: &[Vec3], capsules: &[Capsule]) {
        let p = self.params;
        let dt = f64::from(p.dt);
        let gravity_step = f64::from(p.gravity) * dt * dt;
        let n = self.x.len();
        let mut pin_target = vec![None; n];
        for (k, &i) in self.pin_indices.iter().enumerate() {
            pin_target[i] = pins.get(k).map(|t| t.as_dvec3());
        }
        let masses = self.model.masses(p.density);
        let mut inertial = Vec::with_capacity(n);
        let mut candidate = Vec::with_capacity(n);
        for i in 0..n {
            let inert = self.x[i] + (self.v[i] + self.blown(i, f64::from(masses[i]), dt)) * dt;
            let dy = ((self.v_prev[i].y - self.v[i].y) * dt).clamp(0.0, gravity_step);
            match pin_target[i] {
                Some(t) => {
                    inertial.push(t);
                    candidate.push(t);
                }
                None => {
                    inertial.push(inert);
                    candidate.push(self.project(inert - DVec3::new(0.0, dy, 0.0), capsules));
                }
            }
        }
        let use_nedo = self.uses_nedo();
        if use_nedo && self.history.is_none() {
            let init = self.weights.as_ref().map_or(1e-4, |w| w.initial_scale);
            self.history = Some(NedoHistory::new(n, init));
        }
        let max_log = f64::from(ClothParams::max_log_scale());
        let mut history_slot = self.history.take();
        for _ in 0..p.iterations {
            let g = gradient(
                &self.model,
                &p,
                &EnergyInput {
                    x: &candidate,
                    inertial: &inertial,
                    capsules,
                },
            );
            let proposal: Vec<DVec3> = match (use_nedo, &self.weights, &mut history_slot) {
                (true, Some(weights), Some(history)) => {
                    let out = forward_cpu(
                        weights,
                        &self.model.neighbors,
                        &g,
                        history,
                        &self.model.pinned,
                    );
                    let proposal: Vec<DVec3> = (0..n)
                        .map(|i| match pin_target[i] {
                            Some(t) => t,
                            None => self.project(candidate[i] + out.update[i], capsules),
                        })
                        .collect();
                    history.last_gradient = out.raw_gradient;
                    history.last_update = proposal
                        .iter()
                        .zip(&candidate)
                        .map(|(a, b)| *a - *b)
                        .collect();
                    history.log_scale = out.log_scale.map(|l| l.min(max_log));
                    proposal
                }
                _ => (0..n)
                    .map(|i| match pin_target[i] {
                        Some(t) => t,
                        None => {
                            let d = f64::from(masses[i]) / (dt * dt)
                                + self.diag[i]
                                + contact_diag(candidate[i], capsules, &p);
                            let step = g[i] * (f64::from(p.classic_step) / d);
                            // Même borne que `bounded` de `cloth.wgsl`.
                            let step = step.clamp_length_max(ClothParams::CLASSIC_REACH);
                            self.project(candidate[i] - step, capsules)
                        }
                    })
                    .collect(),
            };
            candidate = proposal;
        }
        self.history = history_slot;
        for i in 0..n {
            self.v_prev[i] = self.v[i];
            self.v[i] = (candidate[i] - self.x[i]) / dt;
            self.x[i] = candidate[i];
        }
    }
}

/// Raideur de contact (diagonale) pour le solveur classique.
pub(crate) fn contact_diag(p: DVec3, capsules: &[Capsule], params: &ClothParams) -> f64 {
    let mut d = 0.0;
    for c in capsules {
        let gap = f64::from(c.distance(p.as_vec3()));
        let pen = f64::from(params.contact_radius) - gap;
        if pen > 0.0 {
            d += 2.0 * f64::from(params.contact_stiffness) * pen / f64::from(params.contact_radius);
        }
    }
    d
}

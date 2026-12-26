//! Ajustement de faisceaux : positions des appareils, points et objectif ensemble, au moindre
//! écart en pixels (Levenberg-Marquardt, points éliminés par complément de Schur).

use glam::{DMat3, DQuat, DVec2, DVec3};
use nalgebra::{DMatrix, DVector, Matrix2x3, Matrix3, SMatrix, SVector};
use rayon::prelude::*;

use crate::geom::Camera;

/// Une observation : appareil, point, pixel.
#[derive(Debug, Clone, Copy)]
pub struct Sight {
    /// Appareil.
    pub camera: u32,
    /// Point.
    pub point: u32,
    /// Pixel.
    pub at: DVec2,
}

/// Objectif : focale, distorsion.
const LENS: usize = 3;

type Row = SMatrix<f64, 2, 9>;

/// Écart d'une observation et ses dérivées : (rotation, translation, objectif), point.
fn slope(c: &Camera, p: DVec3, at: DVec2) -> Option<(DVec2, Row, Matrix2x3<f64>)> {
    let turned = c.rot * p;
    let v = turned + c.t;
    if v.z < 1e-6 {
        return None;
    }
    let q = v.truncate() / v.z;
    let r2 = q.length_squared();
    let bend = 1.0 + r2 * (c.k[0] + r2 * c.k[1]);
    let gap = q * bend * c.focal + c.middle() - at;
    // ∂(q·bend)/∂q
    let db = 2.0 * c.k[0] + 4.0 * r2 * c.k[1];
    let (a, b, d) = (
        bend + q.x * q.x * db,
        q.x * q.y * db,
        bend + q.y * q.y * db,
    );
    // ∂q/∂v
    let dq = [
        DVec3::new(1.0, 0.0, -q.x) / v.z,
        DVec3::new(0.0, 1.0, -q.y) / v.z,
    ];
    let dv = [
        (dq[0] * a + dq[1] * b) * c.focal,
        (dq[0] * b + dq[1] * d) * c.focal,
    ];
    let mut row = Row::zeros();
    let mut point = Matrix2x3::zeros();
    let back = c.rot.transpose();
    for (i, dv) in dv.into_iter().enumerate() {
        // R ← exp(w)·R : ∂v/∂w = −[R·p]×
        let w = turned.cross(dv);
        let p = back * dv;
        for k in 0..3 {
            row[(i, k)] = w[k];
            row[(i, 3 + k)] = dv[k];
            point[(i, k)] = p[k];
        }
        row[(i, 6)] = q[i] * bend;
        row[(i, 7)] = q[i] * r2 * c.focal;
        row[(i, 8)] = q[i] * r2 * r2 * c.focal;
    }
    Some((gap, row, point))
}

/// Coût de Huber d'un écart, et son poids.
fn huber(e: f64, limit: f64) -> (f64, f64) {
    if e <= limit {
        (e * e, 1.0)
    } else {
        (limit * (2.0 * e - limit), limit / e)
    }
}

fn cost(cameras: &[Camera], points: &[DVec3], sights: &[Sight], limit: f64) -> f64 {
    sights
        .iter()
        .map(|s| {
            let gap = cameras[s.camera as usize]
                .project(points[s.point as usize])
                .map_or(1e3, |q| q.distance(s.at));
            huber(gap, limit).0
        })
        .sum()
}

/// Ajuste tout. `lens` : l'objectif, commun à toutes les photos, est ajusté aussi. `points_too` :
/// sans lui, seuls les appareils bougent. Les observations doivent être rangées par point.
pub fn adjust(
    cameras: &mut [Camera],
    points: &mut [DVec3],
    sights: &[Sight],
    lens: bool,
    points_too: bool,
    limit: f64,
    rounds: usize,
) {
    let n = cameras.len() * 6;
    let size = n + if lens { LENS } else { 0 };
    let mut groups: Vec<&[Sight]> = sights.chunk_by(|a, b| a.point == b.point).collect();
    groups.retain(|g| !g.is_empty());
    let mut damp = 1e-4;
    let mut now = cost(cameras, points, sights, limit);
    for _ in 0..rounds {
        let mut better = false;
        for _ in 0..6 {
            // Chaque groupe de points donne sa part du système réduit ; on additionne.
            let part = |groups: &[&[Sight]]| {
                let mut h = DMatrix::<f64>::zeros(size, size);
                let mut g = DVector::<f64>::zeros(size);
                let mut kept = Vec::with_capacity(groups.len());
                let mut cross: Vec<(usize, SMatrix<f64, 6, 3>)> = Vec::new();
                for sights in groups {
                    let p = points[sights[0].point as usize];
                    let mut v = Matrix3::<f64>::zeros();
                    let mut gp = SVector::<f64, 3>::zeros();
                    let mut wide = SMatrix::<f64, LENS, 3>::zeros();
                    cross.clear();
                    for s in *sights {
                        let Some((gap, jc, jp)) = slope(&cameras[s.camera as usize], p, s.at) else {
                            continue;
                        };
                        let w = huber(gap.length(), limit).1;
                        let gap = SVector::<f64, 2>::new(gap.x, gap.y);
                        let at = s.camera as usize * 6;
                        let hc = jc.transpose() * jc * w;
                        let gc = jc.transpose() * gap * w;
                        for a in 0..6 {
                            g[at + a] -= gc[a];
                            for b in 0..6 {
                                h[(at + a, at + b)] += hc[(a, b)];
                            }
                        }
                        if lens {
                            for a in 0..LENS {
                                g[n + a] -= gc[6 + a];
                                for b in 0..6 {
                                    h[(n + a, at + b)] += hc[(6 + a, b)];
                                    h[(at + b, n + a)] += hc[(6 + a, b)];
                                }
                                for b in 0..LENS {
                                    h[(n + a, n + b)] += hc[(6 + a, 6 + b)];
                                }
                            }
                        }
                        v += jp.transpose() * jp * w;
                        gp -= jp.transpose() * gap * w;
                        let x = jc.transpose() * jp * w;
                        cross.push((at, x.fixed_view::<6, 3>(0, 0).into_owned()));
                        wide += x.fixed_view::<LENS, 3>(6, 0);
                    }
                    if !points_too {
                        continue;
                    }
                    for i in 0..3 {
                        v[(i, i)] = v[(i, i)] * (1.0 + damp) + 1e-12;
                    }
                    let Some(back) = v.try_inverse() else {
                        continue;
                    };
                    for (i, a) in &cross {
                        let left = a * back;
                        let gc = left * gp;
                        for r in 0..6 {
                            g[i + r] -= gc[r];
                        }
                        for (j, b) in &cross {
                            let m = left * b.transpose();
                            for r in 0..6 {
                                for c in 0..6 {
                                    h[(i + r, j + c)] -= m[(r, c)];
                                }
                            }
                        }
                        if lens {
                            let m = left * wide.transpose();
                            for r in 0..6 {
                                for c in 0..LENS {
                                    h[(i + r, n + c)] -= m[(r, c)];
                                    h[(n + c, i + r)] -= m[(r, c)];
                                }
                            }
                        }
                    }
                    if lens {
                        let left = wide * back;
                        let gc = left * gp;
                        let m = left * wide.transpose();
                        for r in 0..LENS {
                            g[n + r] -= gc[r];
                            for c in 0..LENS {
                                h[(n + r, n + c)] -= m[(r, c)];
                            }
                        }
                    }
                    kept.push((sights[0].point, back, gp, cross.clone(), wide));
                }
                (h, g, kept)
            };
            let parts: Vec<_> = groups
                .par_chunks(groups.len().div_ceil(16).max(64))
                .map(part)
                .collect();
            let mut h = DMatrix::<f64>::zeros(size, size);
            let mut g = DVector::<f64>::zeros(size);
            for (ph, pg, _) in &parts {
                h += ph;
                g += pg;
            }
            for i in 0..size {
                h[(i, i)] = h[(i, i)] * (1.0 + damp) + 1e-9;
            }
            let Some(step) = h.cholesky().map(|c| c.solve(&g)) else {
                damp *= 10.0;
                continue;
            };
            let mut next = cameras.to_vec();
            for (i, c) in next.iter_mut().enumerate() {
                let d = |k: usize| step[i * 6 + k];
                let turn = DQuat::from_scaled_axis(DVec3::new(d(0), d(1), d(2)));
                c.rot = DMat3::from_quat((turn * DQuat::from_mat3(&c.rot)).normalize());
                c.t += DVec3::new(d(3), d(4), d(5));
                if lens {
                    c.focal += step[n];
                    c.k[0] += step[n + 1];
                    c.k[1] += step[n + 2];
                }
            }
            let mut moved = points.to_vec();
            for (point, back, gp, cross, wide) in parts.iter().flat_map(|p| &p.2) {
                let mut r = *gp;
                for (at, x) in cross {
                    r -= x.transpose() * step.fixed_rows::<6>(*at);
                }
                if lens {
                    r -= wide.transpose() * step.fixed_rows::<LENS>(n);
                }
                let d = back * r;
                moved[*point as usize] += DVec3::new(d[0], d[1], d[2]);
            }
            let then = cost(&next, &moved, sights, limit);
            if then < now && next.iter().all(|c| c.focal > 1.0) {
                let gain = (now - then) / now.max(1e-12);
                cameras.copy_from_slice(&next);
                points.copy_from_slice(&moved);
                now = then;
                damp = (damp * 0.2).max(1e-9);
                better = gain > 1e-5;
                break;
            }
            damp *= 8.0;
        }
        if !better {
            break;
        }
    }
}

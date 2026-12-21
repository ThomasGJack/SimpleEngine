//! Énergie d'Euler implicite (« incremental potential ») du tissu et son gradient, sur CPU en
//! double précision : la référence des shaders WGSL. Formules reprises de NeDO
//! (`nedo/energy/kernels.py`, Apache 2.0) : inertie, étirement (néo-hookéen de surface,
//! prolongement C¹), flexion (angle diédral), gravité, contact avec les capsules du corps.

use glam::DVec3;

use crate::{Capsule, ClothModel, ClothParams};

/// Énergie d'étirement d'une face et son gradient par rapport aux deux arêtes `a`, `b`.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn stretching(
    a: DVec3,
    b: DVec3,
    m: [f64; 4],
    area: f64,
    mu: f64,
    bulk: f64,
    slope: f64,
) -> (f64, DVec3, DVec3) {
    let [m00, m10, m01, m11] = m;
    let f0 = a * m00 + b * m10;
    let f1 = a * m01 + b * m11;
    let cross = f0.cross(f1);
    let det = cross.dot(cross);
    let ratio = det.max(1e-20).sqrt();
    let invariant = f0.dot(f0) + f1.dot(f1);
    let mut density = 0.5 * mu * (invariant - 2.0 * ratio) + 0.5 * bulk * (ratio - 1.0).powi(2);
    let mut derivative = (bulk * (ratio - 1.0) - mu) / (2.0 * ratio);
    if det < 1e-20 {
        density += slope * (det - 1e-20);
        derivative = slope;
    }
    let p0 = (f0 * mu + f1.cross(cross) * (2.0 * derivative)) * area;
    let p1 = (f1 * mu + cross.cross(f0) * (2.0 * derivative)) * area;
    (area * density, p0 * m00 + p1 * m01, p0 * m10 + p1 * m11)
}

fn normal_derivative(normal: DVec3, length: f64, gradient: DVec3) -> DVec3 {
    (gradient - normal * normal.dot(gradient)) / length
}

/// Énergie de flexion d'une charnière (x0, x1 opposés ; x2, x3 arête partagée) et gradients.
#[must_use]
pub fn bending(x: [DVec3; 4], weight: f64) -> (f64, [DVec3; 4]) {
    let [x0, x1, x2, x3] = x;
    let (a, b, c, d) = (x2 - x0, x3 - x0, x3 - x1, x2 - x1);
    let (first, second, edge) = (a.cross(b), c.cross(d), x3 - x2);
    let (al, bl, el) = (first.length(), second.length(), edge.length());
    if al < 1e-6 || bl < 1e-6 || el < 1e-6 {
        return (0.0, [DVec3::ZERO; 4]);
    }
    let (n1, n2, tangent) = (first / al, second / bl, edge / el);
    let cross = n1.cross(n2);
    let (cosine, sine) = (n1.dot(n2), tangent.dot(cross));
    let angle = sine.atan2(cosine);
    let scale = weight * angle / (cosine * cosine + sine * sine);
    let (dc, ds) = (-sine * scale, cosine * scale);
    let g1 = normal_derivative(n1, al, n2 * dc + n2.cross(tangent) * ds);
    let g2 = normal_derivative(n2, bl, n1 * dc + tangent.cross(n1) * ds);
    let ge = normal_derivative(tangent, el, cross * ds);
    let (ga, gb, gc, gd) = (b.cross(g1), g1.cross(a), d.cross(g2), g2.cross(c));
    (
        0.5 * weight * angle * angle,
        [-ga - gb, -gc - gd, ga + gd - ge, gb + gc + ge],
    )
}

/// Potentiel de contact (NeDO) : (énergie, charge) pour une distance à la surface.
#[must_use]
pub fn contact_potential(distance: f64, radius: f64, stiffness: f64) -> (f64, f64) {
    let penetration = (radius - distance).max(0.0);
    let load = stiffness * (penetration / radius) * penetration;
    (load * penetration / 3.0, load)
}

/// Entrées d'une évaluation.
#[derive(Debug, Clone, Copy)]
pub struct EnergyInput<'a> {
    /// Positions candidates.
    pub x: &'a [DVec3],
    /// Positions inertielles (x + dt · v).
    pub inertial: &'a [DVec3],
    /// Capsules du corps.
    pub capsules: &'a [Capsule],
}

fn capsule_term(p: DVec3, capsule: &Capsule, params: &ClothParams) -> (f64, DVec3) {
    let a = capsule.a.as_dvec3();
    let ab = capsule.b.as_dvec3() - a;
    let len2 = ab.length_squared();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = p - (a + ab * t);
    let len = d.length();
    if len < 1e-9 {
        return (0.0, DVec3::ZERO);
    }
    let normal = d / len;
    let gap = len - f64::from(capsule.radius);
    let (value, load) = contact_potential(
        gap,
        f64::from(params.contact_radius),
        f64::from(params.contact_stiffness),
    );
    (value, -normal * load)
}

/// Énergie totale.
#[must_use]
pub fn energy(model: &ClothModel, params: &ClothParams, input: &EnergyInput<'_>) -> f64 {
    let dt = f64::from(params.dt);
    let g = f64::from(params.gravity);
    let mu = f64::from(params.tri_ke);
    let (bulk, slope) = params.stretching_coefficients();
    let mut total = 0.0;
    for (i, &x) in input.x.iter().enumerate() {
        let m = f64::from(model.vertex_area[i] * params.density);
        let d = x - input.inertial[i];
        total += m * d.dot(d) / (2.0 * dt * dt) + g * m * x.y;
        for c in input.capsules {
            total += capsule_term(x, c, params).0;
        }
    }
    for (f, (dm, area)) in model
        .faces
        .iter()
        .zip(model.dm_inverse.iter().zip(&model.area))
    {
        let [i, j, k] = f.map(|v| input.x[v as usize]);
        total += stretching(
            j - i,
            k - i,
            dm.map(f64::from),
            f64::from(*area),
            mu,
            bulk,
            slope,
        )
        .0;
    }
    for (h, len) in model.hinges.iter().zip(&model.hinge_length) {
        let w = f64::from(params.edge_ke) * f64::from(*len);
        total += bending(h.map(|v| input.x[v as usize]), w).0;
    }
    total
}

/// Gradient de l'énergie par rapport à chaque sommet.
#[must_use]
pub fn gradient(model: &ClothModel, params: &ClothParams, input: &EnergyInput<'_>) -> Vec<DVec3> {
    let dt = f64::from(params.dt);
    let g = f64::from(params.gravity);
    let mu = f64::from(params.tri_ke);
    let (bulk, slope) = params.stretching_coefficients();
    let mut out: Vec<DVec3> = input
        .x
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let m = f64::from(model.vertex_area[i] * params.density);
            let mut total = (x - input.inertial[i]) * (m / (dt * dt));
            total.y += g * m;
            for c in input.capsules {
                total += capsule_term(x, c, params).1;
            }
            total
        })
        .collect();
    for (f, (dm, area)) in model
        .faces
        .iter()
        .zip(model.dm_inverse.iter().zip(&model.area))
    {
        let [i, j, k] = f.map(|v| input.x[v as usize]);
        let (_, g1, g2) = stretching(
            j - i,
            k - i,
            dm.map(f64::from),
            f64::from(*area),
            mu,
            bulk,
            slope,
        );
        out[f[0] as usize] -= g1 + g2;
        out[f[1] as usize] += g1;
        out[f[2] as usize] += g2;
    }
    for (h, len) in model.hinges.iter().zip(&model.hinge_length) {
        let w = f64::from(params.edge_ke) * f64::from(*len);
        let (_, grads) = bending(h.map(|v| input.x[v as usize]), w);
        for (v, gr) in h.iter().zip(grads) {
            out[*v as usize] += gr;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn gradient_matches_finite_differences() {
        let model = ClothModel::square(0.6, 4, 1.0, false).unwrap();
        let params = ClothParams::default();
        // Positions déformées (étirement, pli) pour activer tous les termes.
        let x: Vec<DVec3> = model
            .rest
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let p = p.as_dvec3();
                DVec3::new(
                    p.x * 1.1 + 0.01 * (i as f64).sin(),
                    p.y + 0.05 * (p.x * 7.0).sin() + 0.02 * (i as f64 * 0.7).cos(),
                    p.z * 0.95,
                )
            })
            .collect();
        let inertial: Vec<DVec3> = model.rest.iter().map(|p| p.as_dvec3()).collect();
        let capsules = [Capsule {
            a: Vec3::new(-1.0, 0.9, 0.0),
            b: Vec3::new(1.0, 0.9, 0.0),
            radius: 0.097,
        }];
        let input = EnergyInput {
            x: &x,
            inertial: &inertial,
            capsules: &capsules,
        };
        let grad = gradient(&model, &params, &input);
        let h = 1e-7;
        let mut worst = 0.0f64;
        let scale = grad
            .iter()
            .map(|g| g.abs().max_element())
            .fold(0.0, f64::max);
        for v in 0..x.len() {
            for axis in 0..3 {
                let mut plus = x.clone();
                let mut minus = x.clone();
                plus[v][axis] += h;
                minus[v][axis] -= h;
                let ep = energy(&model, &params, &EnergyInput { x: &plus, ..input });
                let em = energy(&model, &params, &EnergyInput { x: &minus, ..input });
                let fd = (ep - em) / (2.0 * h);
                worst = worst.max((fd - grad[v][axis]).abs() / scale);
            }
        }
        assert!(worst < 1e-5, "écart relatif {worst}");
    }

    #[test]
    fn flat_cloth_has_no_bending() {
        let model = ClothModel::square(1.0, 3, 0.0, false).unwrap();
        for h in &model.hinges {
            let (e, _) = bending(h.map(|v| model.rest[v as usize].as_dvec3()), 1.0);
            assert!(e.abs() < 1e-12);
        }
    }
}

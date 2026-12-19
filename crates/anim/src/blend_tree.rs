//! Poids des blend trees : 1D (repos → marche → course selon la vitesse) et 2D (direction,
//! interpolation « gradient band » cartésienne). La somme des poids vaut toujours 1.

use glam::Vec2;

/// Poids 1D : `thresholds` croissants, `x` la valeur du paramètre. Deux voisins au plus ont
/// un poids non nul ; en dehors des bornes, le premier ou le dernier reçoit tout.
pub fn weights_1d(thresholds: &[f32], x: f32, out: &mut Vec<f32>) {
    out.clear();
    out.resize(thresholds.len(), 0.0);
    let n = thresholds.len();
    if n == 0 {
        return;
    }
    if !x.is_finite() || x <= thresholds[0] {
        out[0] = 1.0;
        return;
    }
    if x >= thresholds[n - 1] {
        out[n - 1] = 1.0;
        return;
    }
    let next = thresholds.partition_point(|&t| t <= x).min(n - 1);
    let prev = next.saturating_sub(1);
    let span = thresholds[next] - thresholds[prev];
    let f = if span > 0.0 {
        (x - thresholds[prev]) / span
    } else {
        1.0
    };
    out[prev] = 1.0 - f;
    out[next] += f;
}

/// Poids 2D (« gradient band ») : pour chaque point `i`, le minimum sur `j ≠ i` de
/// `1 − (p − pᵢ)·(pⱼ − pᵢ) / |pⱼ − pᵢ|²`, borné à [0, 1], puis normalisé. Exact sur les
/// points d'échantillon, continu entre eux.
pub fn weights_2d(points: &[Vec2], p: Vec2, out: &mut Vec<f32>) {
    out.clear();
    out.resize(points.len(), 0.0);
    if points.is_empty() {
        return;
    }
    if points.len() == 1 || !p.is_finite() {
        out[0] = 1.0;
        return;
    }
    let mut total = 0.0;
    for (i, pi) in points.iter().enumerate() {
        let mut w = 1.0_f32;
        for (j, pj) in points.iter().enumerate() {
            if i == j {
                continue;
            }
            let d = *pj - *pi;
            let len2 = d.length_squared();
            if len2 <= 1e-12 {
                continue;
            }
            w = w.min((1.0 - (p - *pi).dot(d) / len2).clamp(0.0, 1.0));
        }
        out[i] = w;
        total += w;
    }
    if total > 1e-9 {
        for w in out.iter_mut() {
            *w /= total;
        }
    } else {
        // Hors de l'enveloppe : le plus proche reçoit tout.
        let nearest = points
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.distance_squared(p).total_cmp(&b.1.distance_squared(p)))
            .map_or(0, |(i, _)| i);
        out.iter_mut().for_each(|w| *w = 0.0);
        out[nearest] = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_d_interpolates_between_neighbours() {
        let mut w = Vec::new();
        weights_1d(&[0.0, 1.4, 4.0], 0.7, &mut w);
        assert!((w[0] - 0.5).abs() < 1e-6 && (w[1] - 0.5).abs() < 1e-6 && w[2] == 0.0);
        weights_1d(&[0.0, 1.4, 4.0], 4.0, &mut w);
        assert_eq!(w, vec![0.0, 0.0, 1.0]);
        weights_1d(&[0.0, 1.4, 4.0], -3.0, &mut w);
        assert_eq!(w, vec![1.0, 0.0, 0.0]);
        weights_1d(&[0.0, 1.4, 4.0], 1.4, &mut w);
        assert!((w[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn two_d_exact_on_samples_and_normalized() {
        let pts = [
            Vec2::ZERO,
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(-1.0, 0.0),
        ];
        let mut w = Vec::new();
        for (i, p) in pts.iter().enumerate() {
            weights_2d(&pts, *p, &mut w);
            assert!((w[i] - 1.0).abs() < 1e-5, "{i} {w:?}");
        }
        weights_2d(&pts, Vec2::new(0.5, 0.5), &mut w);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(
            w[1] > 0.0 && w[3] > 0.0 && w[2] == 0.0 && w[4] == 0.0,
            "{w:?}"
        );
        assert!((w[1] - w[3]).abs() < 1e-5, "symétrie {w:?}");
    }
}

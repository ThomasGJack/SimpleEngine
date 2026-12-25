//! Filtre passe-bas de Butterworth du deuxième ordre, passé à l'aller puis au retour : la courbe
//! est lissée sans être décalée dans le temps. C'est celui des mesures de marche.

/// Lisse `values` (échantillons à `rate` Hz) à `cutoff` Hz.
pub(super) fn smooth(values: &mut [f32], rate: f32, cutoff: f32) {
    // Au-delà du quart de la cadence, il ne reste presque rien à lisser.
    if values.len() < 4 || cutoff >= rate * 0.45 {
        return;
    }
    // Deux passages : la coupure de chacun est relevée pour que l'ensemble coupe à `cutoff`.
    let k = (std::f32::consts::PI * cutoff / 0.802 / rate)
        .min(1.4)
        .tan();
    let q = std::f32::consts::SQRT_2;
    let norm = 1.0 / (1.0 + q * k + k * k);
    let (b0, b1) = (k * k * norm, 2.0 * k * k * norm);
    let (a1, a2) = (2.0 * (k * k - 1.0) * norm, (1.0 - q * k + k * k) * norm);
    // Bords prolongés par symétrie autour du dernier point : pas de saut au départ.
    let pad = ((rate / cutoff).ceil() as usize).clamp(1, values.len() - 1);
    let (first, last) = (values[0], values[values.len() - 1]);
    let mut wide: Vec<f32> = (1..=pad).rev().map(|i| 2.0 * first - values[i]).collect();
    wide.extend_from_slice(values);
    wide.extend((1..=pad).map(|i| 2.0 * last - values[values.len() - 1 - i]));
    for _ in 0..2 {
        let start = wide[0];
        let (mut x1, mut x2, mut y1, mut y2) = (start, start, start, start);
        for v in &mut wide {
            let x = *v;
            let y = b0 * x + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            *v = y;
        }
        wide.reverse();
    }
    values.copy_from_slice(&wide[pad..pad + values.len()]);
}

/// Dérivée de `values` échantillonné tous les `dt`.
pub(super) fn slope(values: &[f32], dt: f32) -> Vec<f32> {
    let n = values.len();
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            if a == b {
                0.0
            } else {
                (values[b] - values[a]) / ((b - a) as f32 * dt)
            }
        })
        .collect()
}
